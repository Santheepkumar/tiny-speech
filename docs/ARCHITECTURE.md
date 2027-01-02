# TinySpeech — Architecture & Engineering Knowledge Base

TinySpeech is a lightweight, offline-first desktop speech-to-text (dictation) application built with **Tauri v2**, **Rust**, **React + TypeScript**, and **Telegram's TinyASR** (`dkaraush/tinyasr` + `TelegramMessenger/TinyASR` INT4 models).

---

## 1. Key Capabilities & Engineering Choices

- **Zero-Prompt Offline Model Provisioning**:
  - Bundles `en-ru-uk.tzf.gz` (~32 MiB) and `silero_vad.onnx.gz` (~1.8 MiB) inside `src-tauri/resources/models/`.
  - `ensure_uncompressed_model` stream-decompresses models atomically (`.tmp` → rename) into `app_data_dir/models/` and records a `.gzlen` marker so updated `.gz` bundles invalidate stale extracted files automatically.
- **Battery & Memory Optimizations**:
  - **Lock-Free Global Key Matching**: `ParsedShortcut` compiles into a 64-bit `ShortcutMask` stored in `Arc<AtomicU64>`. System-wide key hooks load the `u64` mask with zero `Mutex` locks and zero heap `String` allocations on non-matching keystrokes.
  - **Lazy Settings Window**: The `main` Settings WebView is closed when not needed and rebuilt on demand via `WebviewWindowBuilder` from the tray icon, avoiding a permanently resident idle WebKit `WebContent` process.
  - **Configurable Idle Model Unload**: `schedule_idle_model_unload` drops `Arc<AsrEngine>` after `idle_unload_minutes` of inactivity (default `10` min, `0` = keep loaded). On the next dictation, `begin_dictation` starts `cpal` audio capture immediately while reloading `AsrEngine` in parallel on the worker thread so no speech is lost.
  - **Throttled Audio & IPC**: `audio.rs` polls empty ringbuffers at `25ms` (~40 Hz), `audio:level` events emit at ~20 Hz (`50ms`), and `AsrEngine` caps threads to `clamp(2, 4)`.
  - **Visibility-Aware UI Polling**: `SettingsWindow` pauses its 2s macOS Accessibility status timer whenever `document.hidden` is true.
- **Background-Only Menu Bar / Tray Presence**:
  - macOS sets `<key>LSUIElement</key><true/>` in `Info.plist` plus `ActivationPolicy::Accessory` in `lib.rs` so TinySpeech never enters `Cmd+Tab`, the Dock, or Recent Apps.
  - `tauri.conf.json` sets `"skipTaskbar": true` on both `main` and `pill` windows for Windows/Linux parity.
- **Floating Dictation Pill (`pill.html`)**:
  - Positioned per-monitor using physical origin + DPI scale factor (`compute_pill_position`).
  - Displays a 7-bar live RMS waveform, partial transcript, and **Stop (`■`)** button in `listening` state; displays spinner + `1–100%` progress bar (`Transcribing X%` / `Finishing X%` / `"Finishing up..."` after 1.5s) + clickable **Cancel (`×`)** button in `transcribing` state.
- **Modular Platform Abstraction (`src-tauri/src/platform/`)**:
  - **macOS (`macos.rs`)**: `CGEventTap` on `CFRunLoopGetMain`, `NSWindow` floating overlay (`orderFrontRegardless` / `orderOut:`), `NSWorkspace` / `NSRunningApplication` focus restore, Carbon/HIToolbox (`TISCopyCurrentKeyboardInputSource`, `UCKeyTranslate`) for layout & `'v'` keycode lookup during paste, `CGEventPostToPid` Chromium Unicode typing, and transient `NSPasteboardItem` + `changeCount`-guarded clipboard restore (`450ms`).
  - **Windows (`windows.rs`)**: `SetWindowsHookExW(WH_KEYBOARD_LL)` with matched-shortcut suppression, `WS_EX_NOACTIVATE` overlay (`SW_SHOWNOACTIVATE`), `GetForegroundWindow`/`SetForegroundWindow` (`AttachThreadInput` fallback), Windows Clipboard History exclusion formats + `GetClipboardSequenceNumber()`-guarded restore, and `SendInput` (`Ctrl+V` / `KEYEVENTF_UNICODE`).
  - **Linux (`linux.rs`)**: Runtime `DisplayServer` detection (`LinuxX11` vs `LinuxWayland`). X11 uses `rdev` hotkeys, `x11rb` (`_NET_ACTIVE_WINDOW`) focus restore, and terminal-aware `Ctrl+Shift+V` vs `Ctrl+V` via `enigo`; Wayland gracefully degrades auto-paste to `CopyOnly` with a Settings notice.
- **Security & FFI Trade-offs**:
  - `tauri.conf.json` uses `"csp": null` to avoid blocking inline/bundled WebView assets during local execution.
  - macOS Objective-C interactions use explicit `objc_msgSend` signatures restricted to pointer/primitive returns rather than struct returns.

---

## 2. System Architecture

```mermaid
flowchart TB
    subgraph OS["Platform Layer (src-tauri/src/platform/)"]
        HK["Global Shortcut\n(macOS: CGEventTap | Win: WH_KEYBOARD_LL | Linux: rdev)"]
        MIC["Microphone\n(cpal Input Stream)"]
        TARGET["Active Input & Clipboard\n(platform::macos / windows / linux)"]
    end

    subgraph Rust["Rust Backend (src-tauri/src/)"]
        SM["DictationStateMachine\n(state.rs: session_id, stop/cancel, is_pasting)"]
        RB["Lock-Free RingBuffer\n(audio.rs: ringbuf HeapRb, async drop)"]
        RES["Resampler & Downmixer\n(audio.rs: -> 16 kHz Mono f32 + RMS)"]
        ASR["TinyASR Engine\n(asr.rs: Arc<Models> + idle unload)"]
        HIST["AppStore\n(history.rs: atomic state.json, max 50 entries)"]
        PASTE["Delivery Pipeline\n(paste.rs: orchestrate_paste_delivery)"]
    end

    subgraph UI["Tauri WebViews (src/)"]
        PILL["Floating Pill\n(DictationPill.tsx)"]
        SET["Lazy Settings & History\n(SettingsWindow.tsx)"]
    end

    HK -->|on_down / on_up| SM
    SM -->|Capture start_app + Start| MIC
    MIC -->|f32 samples| RB
    RB -->|chunks| RES
    RES -->|16kHz Mono| ASR
    RES -->|Throttled 20Hz RMS| PILL
    ASR -->|Partial / Progress events| PILL
    PILL -->|stop_dictation / cancel_dictation| SM
    SM -->|Stop + async drop handle| ASR
    ASR -->|Final text| HIST
    ASR -->|Final text| PASTE
    PASTE -->|Restore focus BEFORE hide| PILL
    PASTE -->|TypeUnicode / Paste Chord / CopyOnly| TARGET
    HIST -->|history:updated| SET
```

---

## 3. Dictation & Zero-Flash Paste Sequence

```mermaid
sequenceDiagram
    participant User
    participant Hotkey as Platform Hook
    participant SM as StateMachine
    participant Audio as cpal + ringbuf
    participant ASR as TinyASR Worker
    participant Pill as Floating Pill
    participant Paste as Paste Pipeline

    User->>Hotkey: Press Shortcut (e.g. RightCmd / Alt+Space)
    Hotkey->>SM: Load AtomicU64 ShortcutMask -> on_down + begin_session()
    SM->>Paste: Record start_app (pid, bundle_id / class)
    SM-->>Audio: Start cpal stream (buffers while engine reloads if idle-unloaded)
    SM-->>Pill: Compute monitor DPI pos + show overlay (no-activate)
    User->>Hotkey: Release / click Stop
    Hotkey->>SM: request_stop()
    SM-->>Audio: Drop handle asynchronously (non-blocking)
    SM-->>Pill: Show progress bar ("Transcribing X%") + Cancel (x)
    ASR->>ASR: Drain chunks (10..85%) -> 92% -> session.finish() -> 100%
    ASR->>Paste: orchestrate_paste_delivery(start_app, is_cancelled, hide_pill)
    Paste->>Paste: Restore start_app BEFORE hide_pill (zero flash)
    Paste->>Pill: Hide overlay
    Paste->>Paste: TypeUnicode OR transient clipboard + paste chord OR CopyOnly
    Paste->>Paste: After 450ms restore clipboard iff changeCount/seq matches
```

---

## 4. Module Reference

| File | Responsibility |
| --- | --- |
| [src-tauri/src/lib.rs](../src-tauri/src/lib.rs) | App startup (`Accessory`), tray icon, lazy Settings window, idle ASR unload, `compute_pill_position`, IPC commands |
| [src-tauri/src/platform/mod.rs](../src-tauri/src/platform/mod.rs) | Cross-platform facade, `DisplayServer` detection (`X11` vs `Wayland`), Linux terminal class helper |
| [src-tauri/src/platform/macos.rs](../src-tauri/src/platform/macos.rs) | macOS `CGEventTap`, `NSWindow` overlay, `NSWorkspace`, Carbon/HIToolbox layout, `NSPasteboard`, `CGEventPostToPid` |
| [src-tauri/src/platform/windows.rs](../src-tauri/src/platform/windows.rs) | Windows `WH_KEYBOARD_LL` hook, `WS_EX_NOACTIVATE` overlay, `SetForegroundWindow`, Win32 clipboard + `SendInput` |
| [src-tauri/src/platform/linux.rs](../src-tauri/src/platform/linux.rs) | Linux X11 (`rdev`, `x11rb`, `enigo` `Ctrl+Shift+V`/`Ctrl+V`) and Wayland `CopyOnly` degradation |
| [src-tauri/src/state.rs](../src-tauri/src/state.rs) | `DictationStateMachine` (`Idle` / `Listening` / `Transcribing`), `session_id`, cancellation & `is_pasting` guards |
| [src-tauri/src/audio.rs](../src-tauri/src/audio.rs) | `cpal` lock-free `ringbuf` capture, `16 kHz` mono resampler, RMS calculation |
| [src-tauri/src/asr.rs](../src-tauri/src/asr.rs) | Streaming `.gz` decompression with `.gzlen` cache marker, `AsrEngine` (`2–4` threads), `SessionTranscript` |
| [src-tauri/src/hotkey.rs](../src-tauri/src/hotkey.rs) | Shortcut validator + zero-allocation packed `u64` `ShortcutMask` |
| [src-tauri/src/paste.rs](../src-tauri/src/paste.rs) | Cross-platform `orchestrate_paste_delivery`, `resolve_paste_target`, `typing_chunks_for_text`, `changeCount` guard |
| [src-tauri/src/history.rs](../src-tauri/src/history.rs) | `AppSettings` (incl. `idle_unload_minutes`) & 50-entry capped `HistoryEntry` persistence (`state.json`) |
| [src/components/DictationPill.tsx](../src/components/DictationPill.tsx) | Floating pill (`pill.html`) with waveform, Stop (`■`), `1–100%` progress bar, Cancel (`×`) |
| [src/components/SettingsWindow.tsx](../src/components/SettingsWindow.tsx) | Settings & History UI (`index.html`), OS-aware presets/recorder, Battery Saver unload option, Wayland banner |

---

## 5. Testing & Diagnostics

1. **Rust Unit & Integration Tests**: `cd src-tauri && cargo test` (43 tests).
2. **Frontend Component Tests**: `npm test` (13 tests via Vitest + React Testing Library).
3. **E2E Browser Tests**: `npx playwright test` (8 tests via Playwright with mocked `__TAURI_INTERNALS__`).
4. **Paste & Power Diagnostics (macOS)**: `tail -f ~/Library/Logs/TinySpeech/paste.log`.
