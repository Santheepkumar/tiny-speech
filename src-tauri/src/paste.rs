use crate::platform::{self, PasteChordKind};
use arboard::Clipboard;

/// Delay between hiding the pill and executing paste (matches OpenWhispr `PASTE_DELAYS.darwin`).
pub const DARWIN_PASTE_DELAY_MS: u64 = 120;
/// Delay before restoring the previous clipboard (matches OpenWhispr `RESTORE_DELAYS.darwin`).
pub const DARWIN_RESTORE_DELAY_MS: u64 = 450;

const MAX_TYPED_UTF16_LEN: usize = 2000;
const MAX_TYPED_CHUNK_LEN: usize = 20;

const TYPED_BROWSER_BUNDLES: &[&str] = &[
    // macOS bundle IDs
    "com.google.Chrome",
    "org.chromium.Chromium",
    "com.brave.Browser",
    "com.microsoft.edgemac",
    "company.thebrowser.Browser",
    "company.thebrowser.dia",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
    "ai.perplexity.comet",
    // Windows executable names (lowercased)
    "chrome.exe",
    "chromium.exe",
    "brave.exe",
    "msedge.exe",
    "arc.exe",
    "vivaldi.exe",
    "opera.exe",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmostAppInfo {
    pub pid: i32,
    pub bundle_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteStrategy {
    CopyOnly,
    TypeUnicode,
    CmdV,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteOutcome {
    TypedUnicode,
    PastedCmdV,
    PastedOsascript,
    CopiedOnly,
    SkippedCancelled,
}

/// Pure helper used to guard paste delivery against late worker completion after Cancel.
pub fn should_abort_paste(is_cancelled: bool) -> bool {
    is_cancelled
}

/// Returns `true` if `bundle_id` belongs to a Chromium-based browser (including channels/PWAs)
/// where synthetic paste chords can be intermittently dropped.
pub fn is_typed_browser_bundle(bundle_id: &str) -> bool {
    if bundle_id.is_empty() {
        return false;
    }
    TYPED_BROWSER_BUNDLES.iter().any(|base| {
        bundle_id == *base
            || bundle_id
                .strip_prefix(base)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Split `text` into UTF-16 chunks suitable for direct Unicode typing.
pub fn typing_chunks_for_text(text: &str) -> Option<Vec<Vec<u16>>> {
    let char_count = text.chars().count();
    let utf16_len = text.encode_utf16().count();
    if char_count <= 1 || utf16_len > MAX_TYPED_UTF16_LEN {
        return None;
    }
    if text.chars().any(|c| c == '\n' || c == '\r' || c.is_control()) {
        return None;
    }

    let mut chunks: Vec<Vec<u16>> = Vec::new();
    let mut current: Vec<u16> = Vec::new();

    for ch in text.chars() {
        let mut buf = [0u16; 2];
        let encoded = ch.encode_utf16(&mut buf);
        if !current.is_empty() && current.len() + encoded.len() > MAX_TYPED_CHUNK_LEN {
            chunks.push(current);
            current = Vec::new();
        }
        current.extend_from_slice(encoded);
    }
    if !current.is_empty() {
        chunks.push(current);
    }

    if chunks.len() > 1 && chunks.last().is_some_and(|c| c.len() == 1) {
        let last = chunks.pop().unwrap();
        if let Some(prev) = chunks.last_mut() {
            if prev.len() > 1 {
                prev.extend_from_slice(&last);
            } else {
                chunks.push(last);
            }
        } else {
            chunks.push(last);
        }
    }

    Some(chunks)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteTargetDecision {
    pub target: Option<FrontmostAppInfo>,
    pub needs_focus_restore: bool,
}

/// Always prefer the app that was focused BEFORE the shortcut was pressed (`start_app`).
/// Never guess another background window if TinySpeech itself was focused when the shortcut fired.
pub fn resolve_paste_target(
    start_app: Option<&FrontmostAppInfo>,
    live_app: Option<&FrontmostAppInfo>,
    self_pid: i32,
) -> PasteTargetDecision {
    if let Some(start) = start_app {
        if start.pid == self_pid {
            return PasteTargetDecision {
                target: None,
                needs_focus_restore: false,
            };
        }
        if start.pid > 0 {
            let needs_focus_restore = live_app.map(|l| l.pid != start.pid).unwrap_or(true);
            return PasteTargetDecision {
                target: Some(start.clone()),
                needs_focus_restore,
            };
        }
    }

    if let Some(live) = live_app {
        if live.pid > 0 && live.pid != self_pid {
            return PasteTargetDecision {
                target: Some(live.clone()),
                needs_focus_restore: false,
            };
        }
    }

    PasteTargetDecision {
        target: None,
        needs_focus_restore: false,
    }
}

/// Select the OpenWhispr-style delivery strategy for the resolved target app.
pub fn choose_paste_strategy(
    target_pid: i32,
    self_pid: i32,
    has_access: bool,
    bundle_id: &str,
    plain_layout: bool,
    text: &str,
) -> PasteStrategy {
    if target_pid <= 0 || target_pid == self_pid || !has_access {
        return PasteStrategy::CopyOnly;
    }
    if is_typed_browser_bundle(bundle_id) && plain_layout && typing_chunks_for_text(text).is_some() {
        return PasteStrategy::TypeUnicode;
    }
    PasteStrategy::CmdV
}

/// Restore the user's previous clipboard only if nothing else modified the pasteboard meanwhile.
pub fn should_restore_clipboard(expected_change_count: isize, current_change_count: isize) -> bool {
    expected_change_count == current_change_count
}

pub fn check_accessibility_permission() -> bool {
    platform::check_input_permission()
}

pub fn request_accessibility_permission(app: &tauri::AppHandle) -> bool {
    platform::request_input_permission(app)
}

pub fn frontmost_app_info(app: &tauri::AppHandle) -> Option<FrontmostAppInfo> {
    platform::frontmost_app_info(app)
}

/// Append a structured diagnostic line to `~/Library/Logs/TinySpeech/paste.log` (macOS)
/// or stderr on other platforms.
pub fn log_paste_diag(msg: &str) {
    eprintln!("{msg}");
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        let dir = std::path::PathBuf::from(home).join("Library/Logs/TinySpeech");
        if std::fs::create_dir_all(&dir).is_ok() {
            let log_path = dir.join("paste.log");
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
            {
                use std::io::Write;
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let _ = writeln!(f, "[{ts}] {msg}");
            }
        }
    }
}

/// Trait abstracting OS side effects of `orchestrate_paste_delivery` so cross-platform
/// sequencing (cancel guard -> focus restore -> hide pill -> paste) is unit-tested on every OS.
pub trait PasteDriver {
    fn live_app(&self) -> Option<FrontmostAppInfo>;
    fn has_access(&self) -> bool;
    fn restore_focus(&self, pid: i32) -> bool;
    fn hide_pill(&self);
    fn settle_after_hide(&self, focus_restored: bool);
    fn plain_layout(&self) -> bool;
    fn copy_only(&self, text: &str) -> Result<(), String>;
    fn type_unicode(&self, pid: i32, chunks: &[Vec<u16>]) -> bool;
    fn paste_via_clipboard(
        &self,
        text: &str,
        restore_clipboard: bool,
        target: &FrontmostAppInfo,
    ) -> Result<PasteOutcome, String>;
}

pub fn orchestrate_paste_delivery(
    driver: &dyn PasteDriver,
    text: &str,
    restore_clipboard: bool,
    start_app: Option<&FrontmostAppInfo>,
    self_pid: i32,
    auto_paste_supported: bool,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<PasteOutcome, String> {
    if should_abort_paste(is_cancelled()) {
        driver.hide_pill();
        return Ok(PasteOutcome::SkippedCancelled);
    }
    if text.trim().is_empty() {
        driver.hide_pill();
        return Ok(PasteOutcome::CopiedOnly);
    }

    let live_app = driver.live_app();
    let decision = resolve_paste_target(start_app, live_app.as_ref(), self_pid);
    let has_access = driver.has_access() && auto_paste_supported;

    let start_desc = start_app
        .map(|a| format!("({}, {})", a.pid, a.bundle_id))
        .unwrap_or_else(|| "none".to_string());
    let live_desc = live_app
        .as_ref()
        .map(|a| format!("({}, {})", a.pid, a.bundle_id))
        .unwrap_or_else(|| "none".to_string());

    let Some(target) = decision.target else {
        driver.hide_pill();
        if should_abort_paste(is_cancelled()) {
            return Ok(PasteOutcome::SkippedCancelled);
        }
        driver.copy_only(text)?;
        log_paste_diag(&format!(
            "[paste] start={start_desc} live={live_desc} target=none strategy=CopyOnly outcome=CopiedOnly"
        ));
        return Ok(PasteOutcome::CopiedOnly);
    };

    let mut focus_restored = false;
    if decision.needs_focus_restore {
        if !driver.restore_focus(target.pid) {
            driver.hide_pill();
            if should_abort_paste(is_cancelled()) {
                return Ok(PasteOutcome::SkippedCancelled);
            }
            driver.copy_only(text)?;
            log_paste_diag(&format!(
                "[paste] start={start_desc} live={live_desc} target=({}, {}) focus_restore_failed=true outcome=CopiedOnly",
                target.pid, target.bundle_id
            ));
            return Ok(PasteOutcome::CopiedOnly);
        }
        focus_restored = true;
    }

    driver.hide_pill();
    if should_abort_paste(is_cancelled()) {
        return Ok(PasteOutcome::SkippedCancelled);
    }

    driver.settle_after_hide(focus_restored);

    if driver.live_app().is_some_and(|a| a.pid != target.pid) {
        let _ = driver.restore_focus(target.pid);
    }

    if should_abort_paste(is_cancelled()) {
        return Ok(PasteOutcome::SkippedCancelled);
    }

    let plain_layout = driver.plain_layout();
    let strategy = choose_paste_strategy(
        target.pid,
        self_pid,
        has_access,
        &target.bundle_id,
        plain_layout,
        text,
    );

    match strategy {
        PasteStrategy::CopyOnly => {
            driver.copy_only(text)?;
            log_paste_diag(&format!(
                "[paste] start={start_desc} target=({}, {}, {}) access={has_access} restored={focus_restored} strategy=CopyOnly outcome=CopiedOnly",
                target.pid, target.bundle_id, target.name
            ));
            Ok(PasteOutcome::CopiedOnly)
        }
        PasteStrategy::TypeUnicode => {
            if let Some(chunks) = typing_chunks_for_text(text) {
                if driver.type_unicode(target.pid, &chunks) {
                    log_paste_diag(&format!(
                        "[paste] start={start_desc} target=({}, {}) restored={focus_restored} strategy=TypeUnicode outcome=TypedUnicode",
                        target.pid, target.bundle_id
                    ));
                    return Ok(PasteOutcome::TypedUnicode);
                }
            }
            driver.paste_via_clipboard(text, restore_clipboard, &target)
        }
        PasteStrategy::CmdV => driver.paste_via_clipboard(text, restore_clipboard, &target),
    }
}

struct TauriPasteDriver<'a, F: Fn()> {
    app: &'a tauri::AppHandle,
    hide_pill_fn: std::cell::Cell<Option<F>>,
    start_desc: String,
}

impl<'a, F: Fn()> PasteDriver for TauriPasteDriver<'a, F> {
    fn live_app(&self) -> Option<FrontmostAppInfo> {
        platform::frontmost_app_info(self.app)
    }

    fn has_access(&self) -> bool {
        platform::check_input_permission()
    }

    fn restore_focus(&self, pid: i32) -> bool {
        platform::restore_focus_to_pid(self.app, pid)
    }

    fn hide_pill(&self) {
        if let Some(f) = self.hide_pill_fn.take() {
            f();
        }
    }

    fn settle_after_hide(&self, focus_restored: bool) {
        let settle_ms = if focus_restored { 35 } else { 55 };
        std::thread::sleep(std::time::Duration::from_millis(settle_ms));
    }

    fn plain_layout(&self) -> bool {
        platform::keyboard_is_plain_layout(self.app)
    }

    fn copy_only(&self, text: &str) -> Result<(), String> {
        let mut cb =
            Clipboard::new().map_err(|e| format!("Failed to access system clipboard: {e}"))?;
        cb.set_text(text.to_string())
            .map_err(|e| format!("Failed to copy transcription to clipboard: {e}"))?;
        Ok(())
    }

    fn type_unicode(&self, pid: i32, chunks: &[Vec<u16>]) -> bool {
        platform::type_unicode_into_pid(pid, chunks)
    }

    fn paste_via_clipboard(
        &self,
        text: &str,
        restore_clipboard: bool,
        target: &FrontmostAppInfo,
    ) -> Result<PasteOutcome, String> {
        let previous = if restore_clipboard {
            Clipboard::new().ok().and_then(|mut c| c.get_text().ok())
        } else {
            None
        };

        platform::wait_for_conflicting_modifiers();

        let expected_change_count = platform::write_clipboard_transient(self.app, text)?;
        let chord_res = platform::send_paste_chord(self.app, &target.bundle_id);

        let outcome = match chord_res {
            Ok(PasteChordKind::Osascript) => PasteOutcome::PastedOsascript,
            Ok(PasteChordKind::CmdV | PasteChordKind::CtrlV | PasteChordKind::CtrlShiftV) => {
                PasteOutcome::PastedCmdV
            }
            Err(err) => {
                if platform::current_display_server() == platform::DisplayServer::LinuxWayland {
                    log_paste_diag(&format!(
                        "[paste] Wayland auto-paste unavailable ({err}); keeping transcription on clipboard"
                    ));
                    return Ok(PasteOutcome::CopiedOnly);
                }
                return Err(err);
            }
        };

        log_paste_diag(&format!(
            "[paste] start={} paste=({}, {}) change_count={expected_change_count} outcome={outcome:?}",
            self.start_desc, target.pid, target.bundle_id
        ));

        if let Some(prev) = previous {
            let app_restore = self.app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(DARWIN_RESTORE_DELAY_MS));
                let current = platform::clipboard_change_count(&app_restore);
                if should_restore_clipboard(expected_change_count, current) {
                    if let Ok(mut cb) = Clipboard::new() {
                        let _ = cb.set_text(prev);
                    }
                    log_paste_diag(&format!(
                        "[paste] restored clipboard (change_count matched={current})"
                    ));
                } else {
                    log_paste_diag(&format!(
                        "[paste] skipped clipboard restore (expected={expected_change_count} current={current})"
                    ));
                }
            });
        }

        Ok(outcome)
    }
}

/// Cross-platform transcription delivery with focus locking, zero-flash pill dismissal,
/// mid-flight cancellation checks, and guarded clipboard restore.
pub fn deliver_transcription(
    app: &tauri::AppHandle,
    text: &str,
    restore_clipboard: bool,
    start_app: Option<&FrontmostAppInfo>,
    is_cancelled: impl Fn() -> bool,
    hide_pill: impl Fn(),
) -> Result<PasteOutcome, String> {
    let start_desc = start_app
        .map(|a| format!("({}, {})", a.pid, a.bundle_id))
        .unwrap_or_else(|| "none".to_string());
    let driver = TauriPasteDriver {
        app,
        hide_pill_fn: std::cell::Cell::new(Some(hide_pill)),
        start_desc,
    };
    let self_pid = std::process::id() as i32;
    let auto_paste_supported = platform::current_display_server().auto_paste_supported();
    orchestrate_paste_delivery(
        &driver,
        text,
        restore_clipboard,
        start_app,
        self_pid,
        auto_paste_supported,
        &is_cancelled,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn positive_is_typed_browser_matches_chromium_and_channels() {
        assert!(is_typed_browser_bundle("com.google.Chrome"));
        assert!(is_typed_browser_bundle("com.google.Chrome.canary"));
        assert!(is_typed_browser_bundle("com.brave.Browser"));
        assert!(is_typed_browser_bundle("company.thebrowser.Browser"));
        assert!(is_typed_browser_bundle("com.microsoft.edgemac"));
        assert!(is_typed_browser_bundle("chrome.exe"));
        assert!(is_typed_browser_bundle("msedge.exe"));
    }

    #[test]
    fn negative_is_typed_browser_rejects_non_chromium_apps() {
        assert!(!is_typed_browser_bundle(""));
        assert!(!is_typed_browser_bundle("com.apple.Notes"));
        assert!(!is_typed_browser_bundle("com.apple.TextEdit"));
        assert!(!is_typed_browser_bundle("com.google.ChromeHelper"));
        assert!(!is_typed_browser_bundle("com.antigravity.app"));
        assert!(!is_typed_browser_bundle("notepad.exe"));
    }

    #[test]
    fn positive_typing_chunks_splits_at_20_and_merges_trailing_char() {
        let s21 = "a".repeat(21);
        let chunks = typing_chunks_for_text(&s21).unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), 21);

        let s45 = "b".repeat(45);
        let chunks45 = typing_chunks_for_text(&s45).unwrap();
        assert_eq!(chunks45.len(), 3);
        assert_eq!(chunks45[0].len(), 20);
        assert_eq!(chunks45[1].len(), 20);
        assert_eq!(chunks45[2].len(), 5);
    }

    #[test]
    fn negative_typing_chunks_rejects_single_char_newlines_control_and_long_text() {
        assert!(typing_chunks_for_text("").is_none());
        assert!(typing_chunks_for_text("a").is_none());
        assert!(typing_chunks_for_text("hello\nworld").is_none());
        assert!(typing_chunks_for_text("hello\tworld").is_none());
        assert!(typing_chunks_for_text(&"x".repeat(2001)).is_none());
    }

    #[test]
    fn positive_and_negative_choose_paste_strategy() {
        assert_eq!(
            choose_paste_strategy(0, 100, true, "com.apple.Notes", true, "Hello world"),
            PasteStrategy::CopyOnly
        );
        assert_eq!(
            choose_paste_strategy(100, 100, true, "com.tinyspeech.desktop", true, "Hello world"),
            PasteStrategy::CopyOnly
        );
        assert_eq!(
            choose_paste_strategy(200, 100, false, "com.apple.Notes", true, "Hello world"),
            PasteStrategy::CopyOnly
        );
        assert_eq!(
            choose_paste_strategy(200, 100, true, "com.google.Chrome", true, "Hello world"),
            PasteStrategy::TypeUnicode
        );
        assert_eq!(
            choose_paste_strategy(200, 100, true, "chrome.exe", true, "Hello world"),
            PasteStrategy::TypeUnicode
        );
        assert_eq!(
            choose_paste_strategy(200, 100, true, "com.google.Chrome", false, "Hello world"),
            PasteStrategy::CmdV
        );
        assert_eq!(
            choose_paste_strategy(200, 100, true, "com.google.Chrome", true, "Hello\nworld"),
            PasteStrategy::CmdV
        );
        assert_eq!(
            choose_paste_strategy(200, 100, true, "com.apple.Notes", true, "Hello world"),
            PasteStrategy::CmdV
        );
    }

    #[test]
    fn positive_and_negative_should_restore_clipboard() {
        assert!(should_restore_clipboard(42, 42));
        assert!(!should_restore_clipboard(42, 43));
        assert!(!should_restore_clipboard(42, -1));
    }

    #[test]
    fn positive_resolve_paste_target_restores_original_app_when_focus_drifts() {
        let antigravity = FrontmostAppInfo {
            pid: 15297,
            bundle_id: "com.google.antigravity".into(),
            name: "Antigravity".into(),
        };
        let terminal = FrontmostAppInfo {
            pid: 50595,
            bundle_id: "com.apple.Terminal".into(),
            name: "Terminal".into(),
        };
        let notes = FrontmostAppInfo {
            pid: 92552,
            bundle_id: "com.apple.Notes".into(),
            name: "Notes".into(),
        };

        let d1 = resolve_paste_target(Some(&antigravity), Some(&notes), 93403);
        assert_eq!(d1.target, Some(antigravity.clone()));
        assert!(d1.needs_focus_restore);

        let d2 = resolve_paste_target(Some(&terminal), Some(&notes), 93403);
        assert_eq!(d2.target, Some(terminal));
        assert!(d2.needs_focus_restore);

        let d3 = resolve_paste_target(Some(&notes), Some(&notes), 93403);
        assert_eq!(d3.target, Some(notes));
        assert!(!d3.needs_focus_restore);

        let d4 = resolve_paste_target(None, Some(&antigravity), 93403);
        assert_eq!(d4.target, Some(antigravity));
        assert!(!d4.needs_focus_restore);
    }

    #[test]
    fn negative_resolve_paste_target_never_guesses_another_app_when_self_focused() {
        let self_app = FrontmostAppInfo {
            pid: 93403,
            bundle_id: "com.tinyspeech.desktop".into(),
            name: "TinySpeech".into(),
        };
        let notes = FrontmostAppInfo {
            pid: 92552,
            bundle_id: "com.apple.Notes".into(),
            name: "Notes".into(),
        };

        let d1 = resolve_paste_target(Some(&self_app), Some(&notes), 93403);
        assert_eq!(d1.target, None);
        assert!(!d1.needs_focus_restore);

        let d2 = resolve_paste_target(None, Some(&self_app), 93403);
        assert_eq!(d2.target, None);
        assert!(!d2.needs_focus_restore);
    }

    #[test]
    fn positive_and_negative_should_abort_paste() {
        assert!(should_abort_paste(true));
        assert!(!should_abort_paste(false));
    }

    struct MockPasteDriver {
        live: Option<FrontmostAppInfo>,
        access: bool,
        restore_ok: bool,
        plain: bool,
        events: RefCell<Vec<String>>,
        cancel_after_hide: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    }

    impl PasteDriver for MockPasteDriver {
        fn live_app(&self) -> Option<FrontmostAppInfo> {
            self.live.clone()
        }
        fn has_access(&self) -> bool {
            self.access
        }
        fn restore_focus(&self, pid: i32) -> bool {
            self.events.borrow_mut().push(format!("restore:{pid}"));
            self.restore_ok
        }
        fn hide_pill(&self) {
            self.events.borrow_mut().push("hide_pill".into());
            if let Some(ref flag) = self.cancel_after_hide {
                flag.set(true);
            }
        }
        fn settle_after_hide(&self, _focus_restored: bool) {}
        fn plain_layout(&self) -> bool {
            self.plain
        }
        fn copy_only(&self, text: &str) -> Result<(), String> {
            self.events.borrow_mut().push(format!("copy:{text}"));
            Ok(())
        }
        fn type_unicode(&self, pid: i32, _chunks: &[Vec<u16>]) -> bool {
            self.events.borrow_mut().push(format!("type:{pid}"));
            true
        }
        fn paste_via_clipboard(
            &self,
            text: &str,
            _restore: bool,
            target: &FrontmostAppInfo,
        ) -> Result<PasteOutcome, String> {
            self.events
                .borrow_mut()
                .push(format!("paste:{}:{text}", target.pid));
            Ok(PasteOutcome::PastedCmdV)
        }
    }

    #[test]
    fn positive_orchestrate_restores_focus_before_hide_and_pastes_on_windows_or_linux() {
        let start = FrontmostAppInfo {
            pid: 400,
            bundle_id: "notepad.exe".into(),
            name: "Notepad".into(),
        };
        let drifted = FrontmostAppInfo {
            pid: 500,
            bundle_id: "explorer.exe".into(),
            name: "Explorer".into(),
        };
        let driver = MockPasteDriver {
            live: Some(drifted),
            access: true,
            restore_ok: true,
            plain: true,
            events: RefCell::new(Vec::new()),
            cancel_after_hide: None,
        };
        let res = orchestrate_paste_delivery(
            &driver,
            "Hello cross-platform",
            true,
            Some(&start),
            999,
            true,
            &|| false,
        )
        .unwrap();

        assert_eq!(res, PasteOutcome::PastedCmdV);
        let events = driver.events.borrow().clone();
        // Focus restore happens BEFORE hide_pill, and paste happens AFTER hide_pill
        assert_eq!(events[0], "restore:400");
        assert_eq!(events[1], "hide_pill");
        assert!(events.last().unwrap().starts_with("paste:400:"));
    }

    #[test]
    fn negative_orchestrate_aborts_on_midflight_cancel_and_falls_back_on_wayland() {
        let start = FrontmostAppInfo {
            pid: 400,
            bundle_id: "kitty".into(),
            name: "kitty".into(),
        };
        let cancel_flag = std::rc::Rc::new(std::cell::Cell::new(false));
        let driver_cancel = MockPasteDriver {
            live: Some(start.clone()),
            access: true,
            restore_ok: true,
            plain: false,
            events: RefCell::new(Vec::new()),
            cancel_after_hide: Some(cancel_flag.clone()),
        };

        let res_cancel = orchestrate_paste_delivery(
            &driver_cancel,
            "Should not paste",
            true,
            Some(&start),
            999,
            true,
            &|| cancel_flag.get(),
        )
        .unwrap();
        assert_eq!(res_cancel, PasteOutcome::SkippedCancelled);
        assert_eq!(*driver_cancel.events.borrow(), vec!["hide_pill".to_string()]);

        // Wayland auto_paste_supported=false degrades cleanly to CopyOnly
        let driver_wayland = MockPasteDriver {
            live: Some(start.clone()),
            access: true,
            restore_ok: true,
            plain: false,
            events: RefCell::new(Vec::new()),
            cancel_after_hide: None,
        };
        let res_wayland = orchestrate_paste_delivery(
            &driver_wayland,
            "Wayland text",
            true,
            Some(&start),
            999,
            false,
            &|| false,
        )
        .unwrap();
        assert_eq!(res_wayland, PasteOutcome::CopiedOnly);
        assert_eq!(
            *driver_wayland.events.borrow(),
            vec!["hide_pill".to_string(), "copy:Wayland text".to_string()]
        );
    }
}
