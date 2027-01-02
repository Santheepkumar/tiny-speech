<p align="center">
  <img src="public/logo.png" alt="TinySpeech logo" width="96" height="96" />
</p>

<h1 align="center">TinySpeech</h1>

<p align="center">
  A lightweight, 100% offline desktop speech-to-text dictation app powered by
  <a href="https://huggingface.co/TelegramMessenger/TinyASR">Telegram's TinyASR</a>
  (<code>dkaraush/tinyasr</code>) and <strong>Tauri v2</strong>.
</p>

---

## Features

- **100% Offline, Zero-Prompt Setup** — Bundles the quantized INT4 `en-ru-uk.tzf.gz` (~32 MiB) model and `silero_vad.onnx.gz` (~1.8 MiB) inside the app installer. Models stream-decompress atomically with compressed-size cache validation — no Python runtime, no API keys, no download prompts.
- **Battery & Memory-Optimized Native Rust Backend** —
  - Uses a lock-free `u64` `ShortcutMask` (`AtomicU64`) inside the global keyboard hook so normal typing performs **zero `Mutex` locks and zero heap allocations**.
  - Destroys the Settings WebView on close (`open_settings_window` lazy builder), throttles RMS UI updates to ~20 Hz, caps ASR inference threads (`2–4`), and supports configurable **Idle Model Unload** (default: 10 minutes idle) with seamless reload on the next dictation.
  - Captures audio through a lock-free `ringbuf` with zero heap allocations inside the `cpal` callback and drops the audio stream asynchronously when recording stops.
- **Background-Only Menu Bar / Tray App** — Runs with `LSUIElement = true` (`Info.plist`) and `ActivationPolicy::Accessory` on macOS plus `skipTaskbar: true` on all platforms, staying out of `Cmd+Tab`, Dock Recents, and Windows/Linux taskbars.
- **Highly Customizable Global Shortcuts** — Supports:
  - Standalone side-specific modifiers: `RightCmd`, `RightOption`, `LeftCmd`, `LeftOption`, `RightCtrl`, `LeftCtrl`, `RightShift`, `LeftShift`, `RightWin`, `LeftWin`, `Fn` (macOS)
  - Standalone function keys: `F1`–`F12`
  - Key combos: `Option+Space`, `Alt+Space`, `Ctrl+Space`, `Ctrl+Shift+K`
  - Modes: **Push-to-Talk**, **Toggle**, or **Both** (tap to toggle, hold >= 280ms for push-to-talk)
  - Built-in **Record** button and OS-aware presets
- **Floating Dictation Pill** — Frameless, transparent, always-on-top overlay positioned using monitor origin + DPI scale factor (`compute_pill_position`), showing a live 7-bar RMS waveform, streaming partial transcript, **Stop (`■`)** button, `1–100%` finalization progress bar (`Transcribing X%` / `Finishing X%` / `"Finishing up..."`), and clickable **Cancel (`×`)** button.
- **Modular Cross-Platform Focus & Auto-Paste (`platform/`)** —
  - **macOS (Primary Tested)**: Remembers `start_app` before shortcut press, restores focus *before* hiding the pill (`orderOut:`), uses `CGEventPostToPid` Unicode typing for Chromium browsers on plain layouts, and uses transient `NSPasteboard` markers + modifier-release wait + `kCGSessionEventTap` `Cmd+V` + `changeCount`-guarded clipboard restore (`450ms`).
  - **Windows**: `WH_KEYBOARD_LL` hook with shortcut suppression, `WS_EX_NOACTIVATE` overlay, `GetForegroundWindow`/`SetForegroundWindow`, Win32 clipboard with Windows Clipboard History exclusion + `GetClipboardSequenceNumber()`-guarded restore, and `SendInput` (`Ctrl+V` / `KEYEVENTF_UNICODE`).
  - **Linux**: X11 global hotkeys (`rdev`), `_NET_ACTIVE_WINDOW` focus restore (`x11rb`), and terminal-aware `Ctrl+Shift+V` vs `Ctrl+V` (`enigo`); Wayland sessions fall back cleanly to clipboard copy (`CopyOnly`) with a Settings notice when compositor input injection is restricted.

---

## Architecture

```mermaid
flowchart TB
    subgraph OS["OS / Platform Layer (src-tauri/src/platform/)"]
        HK["Global Shortcut\n(macOS: CGEventTap | Windows: WH_KEYBOARD_LL | Linux: rdev)"]
        MIC["Microphone\n(cpal Input Stream)"]
        TARGET["Active Input & Clipboard\n(platform::macos / windows / linux)"]
    end

    subgraph Rust["Rust Backend (src-tauri/src/)"]
        SM["DictationStateMachine\n(state.rs: session_id, stop/cancel, is_pasting)"]
        RB["Lock-Free RingBuffer\n(audio.rs: ringbuf HeapRb, async drop)"]
        RES["Resampler & Downmixer\n(audio.rs: -> 16 kHz Mono f32 + RMS)"]
        ASR["TinyASR Engine\n(asr.rs: Arc<Models> + idle unload)"]
        HIST["AppStore\n(history.rs: atomic state.json, max 50 entries)"]
        PASTE["Delivery Pipeline\n(paste.rs: orchestrate_paste_delivery -> platform)"]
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

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the sequence diagram, module reference, and engineering notes, and [docs/CHANGES.md](docs/CHANGES.md) for the before-and-after changelog.

---

## Prerequisites

- **Node.js** 18+ and **npm**
- **Rust** stable toolchain (`rustup default stable`)
- **macOS** (primary tested platform; Xcode Command Line Tools required)
- **Windows** (MSVC toolchain + Windows 10/11 SDK for building `.msi`/`.exe`)
- **Linux** (for building `.AppImage`/`.deb` on X11/Wayland):
  `libwebkit2gtk-4.1-dev`, `libasound2-dev`, `libayatana-appindicator3-dev`, `libxdo-dev`, `libxi-dev`, `libxtst-dev`, `librsvg2-dev`

---

## Development & Building

```bash
# Install frontend dependencies
npm install

# Run live desktop app with hot-reload
npm run tauri dev

# Build production macOS .app bundle
npx tauri build --bundles app
```

### macOS Permissions
On first run, grant:
1. **Accessibility** (`System Settings → Privacy & Security → Accessibility`) — for global shortcuts (`CGEventTap`) and auto-paste (`Cmd+V`). TinySpeech provides a **Grant Access** button right inside the Settings banner.
2. **Microphone** — prompted automatically via `NSMicrophoneUsageDescription` the first time you trigger dictation.

---

## Testing

```bash
# Rust unit & integration tests (43 tests, including bundled TinyASR model loading)
cd src-tauri && cargo test

# Frontend component tests (Vitest, 13 tests)
npm test

# End-to-end UI tests (Playwright, 8 tests using mocked __TAURI_INTERNALS__ in Chromium)
npx playwright test

# Live paste & focus diagnostics on macOS
tail -f ~/Library/Logs/TinySpeech/paste.log
```

---

## Project Structure

```text
tinyspeech/
├── docs/
│   ├── ARCHITECTURE.md          # Detailed architecture & engineering notes
│   └── CHANGES.md               # Before-and-after optimization & cross-platform report
├── e2e/
│   └── app.spec.ts              # Playwright E2E tests (8 tests)
├── public/
│   └── logo.png                 # App logo for Settings UI
├── src/
│   ├── components/
│   │   ├── DictationPill.tsx    # Floating waveform pill (Stop / Progress / Cancel)
│   │   └── SettingsWindow.tsx   # Lazy Settings, OS-aware Shortcuts, Power & History
│   ├── lib/tauriBridge.ts       # Thin Tauri IPC wrapper
│   └── types.ts                 # Shared types & shortcut validator/recorder helpers
└── src-tauri/
    ├── icons/                   # App icons (icon.icns, icon.ico, PNGs, tray-template.png)
    ├── resources/models/        # Bundled en-ru-uk.tzf.gz & silero_vad.onnx.gz
    ├── Info.plist               # LSUIElement (no Cmd+Tab/Dock) & NSMicrophoneUsageDescription
    ├── tauri.conf.json          # Window & bundle config (skipTaskbar: true)
    └── src/
        ├── asr.rs               # Streaming gunzip + TinyASR Session & cache marker
        ├── audio.rs             # cpal + lock-free ringbuf + 16 kHz resampler
        ├── history.rs           # Atomic JSON settings (incl. idle_unload_minutes) & history
        ├── hotkey.rs            # Shortcut parser + lock-free u64 ShortcutMask
        ├── lib.rs               # Tray, lazy Settings, idle unload, DPI pill math, IPC
        ├── paste.rs             # Cross-platform paste orchestration & focus locking
        ├── platform/            # Modular OS backends (mod.rs, macos.rs, windows.rs, linux.rs)
        └── state.rs             # DictationStateMachine & session cancellation guards
```

---

## Credits & License

- Speech recognition models & runtime: [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) & [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) (Apache-2.0)
- Focus & paste pipeline inspired by [OpenWhispr/openwhispr](https://github.com/OpenWhispr/openwhispr)
- Built with [Tauri v2](https://tauri.app/)
