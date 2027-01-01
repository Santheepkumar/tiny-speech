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

- **100% Offline, Zero-Prompt Setup** — Bundles the quantized INT4 `en-ru-uk.tzf.gz` (~32 MiB) model and `silero_vad.onnx.gz` (~1.8 MiB) inside the app installer. No Python runtime, no API keys, no download prompts.
- **Memory-Optimized Native Rust Backend** — Stream-decompresses models once and loads them via `tinyasr::Models::load_file` tensor streaming; captures audio through a lock-free `ringbuf` with zero heap allocations inside the `cpal` real-time callback and drops the audio stream immediately when recording stops.
- **Highly Customizable Global Shortcuts** — Supports:
  - Standalone side-specific modifiers: `RightCmd`, `RightOption`, `LeftCmd`, `LeftOption`, `RightCtrl`, `LeftCtrl`, `RightShift`, `LeftShift`, `Fn`
  - Standalone function keys: `F1`–`F12`
  - Key combos: `Option+Space`, `RightOption+Space`, `Ctrl+Shift+K`
  - Modes: **Push-to-Talk**, **Toggle**, or **Both** (tap to toggle, hold >= 280ms for push-to-talk)
  - Built-in **Record** button and one-click presets (`Option+Space`, `RightOption`, `RightCmd`, `F5`)
- **Floating Dictation Pill** — Frameless, transparent, always-on-top overlay with live 7-bar RMS waveform, streaming partial transcript, **Stop (`■`)** button, `"Finishing up..."` slow indicator, and clickable **Cancel (`×`)** button.
- **OpenWhispr-Style Auto-Paste & Focus Locking** — Remembers `start_app` before you press the shortcut, restores focus *before* hiding the pill (zero flash to background apps), uses `CGEventPostToPid` unicode typing for Chromium browsers, and uses transient `NSPasteboard` markers + modifier-release waiting + `kCGSessionEventTap` `Cmd+V` (`8ms` hold) + `changeCount`-guarded clipboard restore for everything else.
- **Menu Bar / System Tray & History** — Runs quietly in the menu bar with a native monochrome template icon, 3-tab Settings & History window (General, Languages, History), and the last 50 dictations saved locally (`state.json`).

---

## Architecture

```mermaid
flowchart TB
    subgraph OS["macOS / OS Layer"]
        HK["Global Shortcut\n(macOS: CGEventTap on CFRunLoopGetMain\nOther: rdev listener)"]
        MIC["Microphone\n(cpal Input Stream)"]
        TARGET["Active Input & Pasteboard\n(CGEventPostToPid / transient NSPasteboard + Cmd+V)"]
    end

    subgraph Rust["Rust Backend (src-tauri/src/)"]
        SM["DictationStateMachine\n(state.rs: session_id, stop/cancel, is_pasting)"]
        RB["Lock-Free RingBuffer\n(audio.rs: ringbuf HeapRb, async drop)"]
        RES["Resampler & Downmixer\n(audio.rs: -> 16 kHz Mono f32 + RMS)"]
        ASR["TinyASR Engine\n(asr.rs: Arc<Models> + Session + Silero VAD)"]
        HIST["AppStore\n(history.rs: atomic state.json, max 50 entries)"]
        PASTE["Delivery Pipeline\n(paste.rs: resolve_paste_target + OpenWhispr paste)"]
    end

    subgraph UI["Tauri WebViews (src/)"]
        PILL["Floating Pill\n(DictationPill.tsx)"]
        SET["Settings & History\n(SettingsWindow.tsx)"]
    end

    HK -->|on_down / on_up| SM
    SM -->|Capture start_app + Start| MIC
    MIC -->|f32 samples| RB
    RB -->|~50ms chunks| RES
    RES -->|16kHz Mono| ASR
    RES -->|Throttled 30Hz RMS| PILL
    ASR -->|Partial events| PILL
    PILL -->|stop_dictation / cancel_dictation| SM
    SM -->|Stop + async drop handle| ASR
    ASR -->|Final text| HIST
    ASR -->|Final text| PASTE
    PASTE -->|Restore focus BEFORE orderOut| PILL
    PASTE -->|TypeUnicode / Cmd+V| TARGET
    HIST -->|history:updated| SET
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the full sequence diagram, design decisions, and module-by-module engineering reference.

---

## Prerequisites

- **Node.js** 18+ and **npm**
- **Rust** stable toolchain (`rustup default stable`)
- **macOS** (primary tested platform; Xcode Command Line Tools required)

---

## Development & Building

```bash
# Install frontend dependencies
npm install

# Run live desktop app with hot-reload (no reinstall needed)
npm run tauri dev

# Build production/debug macOS .app bundle
npx tauri build --bundles app
```

### macOS Permissions
On first run, grant:
1. **Accessibility** (`System Settings → Privacy & Security → Accessibility`) — for global shortcuts (`CGEventTap`) and auto-paste (`Cmd+V`). TinySpeech provides a **Grant Access** button right inside the Settings banner.
2. **Microphone** — prompted automatically via `NSMicrophoneUsageDescription` the first time you trigger dictation.

---

## Testing

```bash
# Rust unit & integration tests (32 tests, including bundled TinyASR model loading)
cd src-tauri && cargo test

# Frontend component tests (Vitest, 8 tests)
npm test

# End-to-end UI tests (Playwright, 5 tests)
npx playwright test

# Live paste & focus diagnostics on macOS
tail -f ~/Library/Logs/TinySpeech/paste.log
```

---

## Project Structure

```text
tinyspeech/
├── docs/
│   └── ARCHITECTURE.md          # Detailed architecture & engineering notes
├── e2e/
│   └── app.spec.ts              # Playwright E2E tests
├── public/
│   └── logo.png                 # App logo for Settings UI
├── src/
│   ├── components/
│   │   ├── DictationPill.tsx    # Floating waveform pill (Stop / Cancel / Finishing)
│   │   └── SettingsWindow.tsx   # Settings, Shortcut Recorder, Languages, History
│   ├── lib/tauriBridge.ts       # Thin Tauri IPC wrapper
│   └── types.ts                 # Shared types & shortcut validator/recorder helpers
└── src-tauri/
    ├── icons/                   # App icons (icon.icns, PNGs, tray-template.png)
    ├── resources/models/        # Bundled en-ru-uk.tzf.gz & silero_vad.onnx.gz
    ├── Info.plist               # NSMicrophoneUsageDescription
    ├── tauri.conf.json          # Window & bundle config
    └── src/
        ├── asr.rs               # Streaming gunzip + TinyASR Session wrapper
        ├── audio.rs             # cpal + lock-free ringbuf + 16 kHz resampler
        ├── history.rs           # Atomic JSON settings & 50-entry history store
        ├── hotkey.rs            # Side-specific/standalone shortcuts + CGEventTap
        ├── lib.rs               # Tray, Accessory policy, IPC, session orchestration
        ├── paste.rs             # OpenWhispr-style paste pipeline & focus locking
        └── state.rs             # DictationStateMachine & session cancellation guards
```

---

## Credits & License

- Speech recognition models & runtime: [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) & [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) (Apache-2.0)
- Focus & paste pipeline inspired by [OpenWhispr/openwhispr](https://github.com/OpenWhispr/openwhispr)
- Built with [Tauri v2](https://tauri.app/)
