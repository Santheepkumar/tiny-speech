# TinySpeech — Before vs. After Update Report

This document summarizes every architectural, cross-platform, background-behavior, battery-optimization, testing, and documentation update made to **TinySpeech**.

---

## 1. Summary Comparison (Before vs. After)

| Area | Before | After |
| :--- | :--- | :--- |
| **macOS `Cmd+Tab` / Dock / Taskbar** | `Info.plist` lacked `LSUIElement`, and `main` lacked `skipTaskbar: true`, allowing TinySpeech to appear in `Cmd+Tab` / Dock Recents during launch or in Windows/Linux taskbars when open. | Added `<key>LSUIElement</key><true/>` to `src-tauri/Info.plist`, set `"skipTaskbar": true` on `main` in `src-tauri/tauri.conf.json`, and preserved `ActivationPolicy::Accessory`. |
| **Global Keyhook Overhead (Battery)** | `CGEventTap` (`hotkey.rs`) locked `Arc<Mutex<ParsedShortcut>>` and cloned a heap `String` on **every system keystroke**. | Replaced with lock-free `AtomicU64` packed `ShortcutMask` (`hotkey.rs`, `platform/macos.rs`) — **zero locks and zero heap allocations** on keystrokes. |
| **Idle Settings WebView (Battery)** | Closing Settings (`main`) called `prevent_close(); window.hide();`, keeping a full WebKit `WebContent` process resident 24/7. | `main` closes cleanly when unneeded and is lazily recreated via `WebviewWindowBuilder` (`open_settings_window`) from the tray icon; `RunEvent::ExitRequested` (`code.is_none()`) keeps the tray app alive. |
| **Idle ASR Memory & Polling (Battery)** | `AsrEngine` stayed in RAM permanently (`2–6` threads); `audio.rs` polled every `12ms`; `audio:level` emitted at `30 Hz`; `SettingsWindow` polled every `2s` even when hidden; `hotkey.rs` polled Accessibility every `2s`. | Added configurable `idle_unload_minutes` (default `10` min, seamless reload while `cpal` buffers audio); capped ASR threads `2–4`; increased empty-buffer sleep to `25ms`; throttled RMS UI emits to `20 Hz` (`50ms`); paused UI polling when `document.hidden`; added `2s → 5s → 10s` permission backoff. |
| **Windows & Linux Compatibility** | Monolithic `hotkey.rs` & `paste.rs` with incomplete `#[cfg(not(target_os = "macos"))]` stubs (`rdev`/`enigo` lacked focus tracking, `hide_pill()`, cancel checks, modifier wait, key suppression, and Wayland handling; `Cargo.toml` emitted unused-dependency warnings on macOS). | Extracted modular `src-tauri/src/platform/` (`mod.rs`, `macos.rs`, `windows.rs`, `linux.rs`), unified `orchestrate_paste_delivery`, added Windows `WH_KEYBOARD_LL` + `WS_EX_NOACTIVATE` + `SendInput` + Win32 Clipboard History exclusion, Linux X11 `x11rb` + `Ctrl+Shift+V` for terminals, Wayland `CopyOnly` fallback + Settings notice, OS-aware UI presets, and gated `Cargo.toml` dependencies. |
| **Multi-Monitor / Retina Pill Placement** | `position_pill_bottom_center` ignored `monitor.position()` and subtracted unscaled logical constants from physical `monitor.size()`. | Extracted pure `compute_pill_position(pos_x, pos_y, width, height, scale_factor)` using monitor origin and DPI scaling. |
| **Model Cache Invalidation** | `ensure_uncompressed_model` skipped extraction whenever `out_path.exists() && len > 0`, risking stale models on upgrade. | Added `.gzlen` source-size marker check alongside atomic `.tmp` → rename extraction (`asr.rs`). |
| **Documentation** | `README.md` listed stale test counts (`32`/`8`/`5`), omitted the `1–100%` progress UI, and `docs/ARCHITECTURE.md` linked to hardcoded `/Users/santheep/...` paths and claimed `"zero HIToolbox"`. | Fixed all test counts (`43` Rust / `13` Vitest / `8` Playwright), replaced hardcoded links with relative paths, documented Carbon/HIToolbox paste usage, `1–100%` progress bar, battery design, and cross-platform behavior. |

---

## 2. File-by-File Changes

### Added Files
- [src-tauri/src/platform/mod.rs](../src-tauri/src/platform/mod.rs) — Platform facade, `DisplayServer` (`MacOS`, `Windows`, `LinuxX11`, `LinuxWayland`), `detect_display_server_from_env`, and `is_linux_terminal_class`.
- [src-tauri/src/platform/macos.rs](../src-tauri/src/platform/macos.rs) — Extracted macOS `CGEventTap` (lock-free `ShortcutMask`), `NSWindow` overlay, `NSWorkspace`, `NSPasteboardItem`, `UCKeyTranslate`, `CGEventPostToPid`, and `osascript` fallback.
- [src-tauri/src/platform/windows.rs](../src-tauri/src/platform/windows.rs) — Win32 `WH_KEYBOARD_LL` (with key suppression), `WS_EX_NOACTIVATE` overlay, `SetForegroundWindow`, `SendInput` (`Ctrl+V` / Unicode), Windows Clipboard History exclusion, and `GetClipboardSequenceNumber()`-guarded restore.
- [src-tauri/src/platform/linux.rs](../src-tauri/src/platform/linux.rs) — Linux X11 (`rdev`, `x11rb` `_NET_ACTIVE_WINDOW`, `enigo` terminal-aware `Ctrl+Shift+V`) and Wayland `CopyOnly` degradation.
- [.github/workflows/ci.yml](../.github/workflows/ci.yml) — Cross-platform CI matrix for `macos-latest`, `windows-latest`, and `ubuntu-22.04`.
- [docs/CHANGES.md](CHANGES.md) — This before-and-after report.

### Modified Files
- [src-tauri/Cargo.toml](../src-tauri/Cargo.toml) — Moved `rdev`/`enigo` under `linux` and added `windows-sys` (`windows`) and `x11rb` (`linux`), eliminating macOS unused-dependency warnings.
- [src-tauri/Info.plist](../src-tauri/Info.plist) — Added `<key>LSUIElement</key><true/>`.
- [src-tauri/tauri.conf.json](../src-tauri/tauri.conf.json) — Added `"skipTaskbar": true` to the `main` window.
- [src-tauri/src/hotkey.rs](../src-tauri/src/hotkey.rs) — Added `TriggerKey`, `ModReq`, lock-free `u64` `ShortcutMask`, `Win`/`Super` aliases, and positive/negative mask tests.
- [src-tauri/src/paste.rs](../src-tauri/src/paste.rs) — Unified `orchestrate_paste_delivery` via `PasteDriver` trait, added Windows Chromium executable matches (`chrome.exe`, `msedge.exe`, etc.), and added unit tests for focus-before-hide ordering, mid-flight cancel abort, and Wayland fallback.
- [src-tauri/src/lib.rs](../src-tauri/src/lib.rs) — Added lazy `open_settings_window`, `schedule_idle_model_unload`, `compute_pill_position`, `platform` + `auto_paste_supported` + `model_loaded` fields on `RuntimeStatus`, non-templated tray icon for Windows/Linux, `20 Hz` RMS throttle, and manifest/DPI unit tests.
- [src-tauri/src/audio.rs](../src-tauri/src/audio.rs) — Increased empty-ringbuffer consumer sleep from `12ms` to `25ms`.
- [src-tauri/src/asr.rs](../src-tauri/src/asr.rs) — Added `.gzlen` cache marker invalidation and capped threads to `2–4`.
- [src-tauri/src/history.rs](../src-tauri/src/history.rs) — Added `idle_unload_minutes` (default `10`, backwards-compatible `#[serde(default)]`) + legacy deserialization test.
- [src/types.ts](../src/types.ts) & [src/components/SettingsWindow.tsx](../src/components/SettingsWindow.tsx) — OS-aware shortcut presets & key recorder (`Alt`/`Win` vs `Option`/`Cmd`), Battery Saver `idle_unload_minutes` selector, Wayland notice banner, idle-sleep status label, and `document.hidden` polling pause.
- [src/components/SettingsWindow.test.tsx](../src/components/SettingsWindow.test.tsx) & [e2e/app.spec.ts](../e2e/app.spec.ts) — Added positive & negative tests for Windows/Linux presets, `idle_unload_minutes`, Wayland notice, `document.hidden` polling pause, and `Ctrl+V` rejection while preserving all existing tests.
- [README.md](../README.md) & [docs/ARCHITECTURE.md](ARCHITECTURE.md) — Updated test counts, links, architecture diagrams, and engineering documentation.

---

## 3. Verification Results

| Check | Before | After |
| :--- | :--- | :--- |
| **Rust (`cd src-tauri && cargo test`)** | `33 passed` (with 2 unused-dep warnings) | **`43 passed; 0 failed`** (`0` crate warnings) |
| **Frontend Unit (`npm test`)** | `9 passed` (2 files) | **`13 passed`** (2 files) |
| **Frontend Build (`npm run build`)** | Passed (`tsc && vite build`) | **Passed** (`tsc && vite build`) |
| **Playwright E2E (`npx playwright test`)** | `6` tests (browser not installed) | **`8 passed`** (`3.1s`, Chromium) |
| **macOS Bundle (`npx tauri build --bundles app`)** | `TinySpeech.app` built & installed | Rebuilt & reinstalled to `/Applications/TinySpeech.app` |
