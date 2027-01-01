use arboard::Clipboard;

/// Delay between hiding the pill and executing paste (matches OpenWhispr `PASTE_DELAYS.darwin`).
pub const DARWIN_PASTE_DELAY_MS: u64 = 120;
/// Delay before restoring the previous clipboard (matches OpenWhispr `RESTORE_DELAYS.darwin`).
pub const DARWIN_RESTORE_DELAY_MS: u64 = 450;

const MAX_TYPED_UTF16_LEN: usize = 2000;
const MAX_TYPED_CHUNK_LEN: usize = 20;

const TYPED_BROWSER_BUNDLES: &[&str] = &[
    "com.google.Chrome",
    "org.chromium.Chromium",
    "com.brave.Browser",
    "com.microsoft.edgemac",
    "company.thebrowser.Browser",
    "company.thebrowser.dia",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
    "ai.perplexity.comet",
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
/// where synthetic `Cmd+V` inserts can be intermittently dropped.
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

/// Split `text` into UTF-16 chunks suitable for `CGEventKeyboardSetUnicodeString`.
/// Mirrors OpenWhispr's `typingChunks(for:)`:
/// - Rejects single-character strings (could trigger single-key shortcuts)
/// - Rejects strings longer than 2000 UTF-16 code units
/// - Rejects newlines and control characters (could submit forms or run commands)
/// - Folds a trailing 1-code-unit chunk into the preceding chunk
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

/// Check if the current process has macOS Accessibility (or post-event) permission.
pub fn check_accessibility_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        unsafe { AXIsProcessTrusted() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Trigger the native macOS Accessibility prompt so TinySpeech registers in
/// System Settings -> Privacy & Security -> Accessibility.
pub fn request_accessibility_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::c_void;
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
            static kAXTrustedCheckOptionPrompt: *const c_void;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            fn CFDictionaryCreate(
                allocator: *const c_void,
                keys: *const *const c_void,
                values: *const *const c_void,
                num_values: isize,
                key_callbacks: *const c_void,
                value_callbacks: *const c_void,
            ) -> *const c_void;
            fn CFRelease(cf: *const c_void);
            static kCFBooleanTrue: *const c_void;
            static kCFTypeDictionaryKeyCallBacks: u8;
            static kCFTypeDictionaryValueCallBacks: u8;
        }
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
            );
            let trusted = AXIsProcessTrustedWithOptions(dict);
            if !dict.is_null() {
                CFRelease(dict);
            }
            trusted
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Append a structured diagnostic line to `~/Library/Logs/TinySpeech/paste.log`.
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

#[cfg(target_os = "macos")]
fn run_on_main_sync<T: Send + 'static>(
    app: &tauri::AppHandle,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    extern "C" {
        fn pthread_main_np() -> i32;
    }
    if unsafe { pthread_main_np() } != 0 {
        return Some(f());
    }
    let (tx, rx) = std::sync::mpsc::channel::<T>();
    if app
        .run_on_main_thread(move || {
            let _ = tx.send(f());
        })
        .is_err()
    {
        return None;
    }
    rx.recv().ok()
}

/// Read the live `NSWorkspace.sharedWorkspace.frontmostApplication` on the main thread.
/// Safe to call from either the main thread (e.g. `CGEventTap` callback) or a worker thread.
pub fn frontmost_app_info(app: &tauri::AppHandle) -> Option<FrontmostAppInfo> {
    #[cfg(target_os = "macos")]
    {
        run_on_main_sync(app, || unsafe { macos_frontmost_app_info() }).flatten()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        None
    }
}

/// OpenWhispr-style transcription delivery with guaranteed return to `start_app`.
/// Restores `start_app` focus BEFORE invoking `hide_pill` to eliminate visible flashes to
/// background apps (such as Notes). Checks `is_cancelled` before mutating clipboard or pasting.
pub fn deliver_transcription(
    app: &tauri::AppHandle,
    text: &str,
    restore_clipboard: bool,
    start_app: Option<&FrontmostAppInfo>,
    is_cancelled: impl Fn() -> bool,
    hide_pill: impl FnOnce(),
) -> Result<PasteOutcome, String> {
    if should_abort_paste(is_cancelled()) {
        hide_pill();
        return Ok(PasteOutcome::SkippedCancelled);
    }
    if text.trim().is_empty() {
        hide_pill();
        return Ok(PasteOutcome::CopiedOnly);
    }

    #[cfg(target_os = "macos")]
    {
        let self_pid = std::process::id() as i32;
        let live_app = frontmost_app_info(app);
        let decision = resolve_paste_target(start_app, live_app.as_ref(), self_pid);
        let has_access = check_accessibility_permission();

        let start_desc = start_app
            .map(|a| format!("({}, {})", a.pid, a.bundle_id))
            .unwrap_or_else(|| "none".to_string());
        let live_desc = live_app
            .as_ref()
            .map(|a| format!("({}, {})", a.pid, a.bundle_id))
            .unwrap_or_else(|| "none".to_string());

        let Some(target) = decision.target else {
            hide_pill();
            if should_abort_paste(is_cancelled()) {
                return Ok(PasteOutcome::SkippedCancelled);
            }
            let mut cb = Clipboard::new()
                .map_err(|e| format!("Failed to access system clipboard: {e}"))?;
            cb.set_text(text.to_string())
                .map_err(|e| format!("Failed to copy transcription to clipboard: {e}"))?;
            log_paste_diag(&format!(
                "[paste] start={start_desc} live={live_desc} target=none strategy=CopyOnly outcome=CopiedOnly"
            ));
            return Ok(PasteOutcome::CopiedOnly);
        };

        // Restore focus to `target` BEFORE hiding the pill so macOS never flashes another app
        let mut focus_restored = false;
        if decision.needs_focus_restore {
            let restored = restore_focus_to_pid(app, target.pid);
            let after_app = frontmost_app_info(app);
            let after_desc = after_app
                .as_ref()
                .map(|a| format!("({}, {})", a.pid, a.bundle_id))
                .unwrap_or_else(|| "none".to_string());
            if !restored {
                hide_pill();
                let mut cb = Clipboard::new()
                    .map_err(|e| format!("Failed to access system clipboard: {e}"))?;
                cb.set_text(text.to_string())
                    .map_err(|e| format!("Failed to copy transcription to clipboard: {e}"))?;
                log_paste_diag(&format!(
                    "[paste] start={start_desc} live={live_desc} after={after_desc} target=({}, {}) focus_restore_failed=true outcome=CopiedOnly",
                    target.pid, target.bundle_id
                ));
                return Ok(PasteOutcome::CopiedOnly);
            }
            focus_restored = true;
            log_paste_diag(&format!(
                "[paste] focus_restored start={start_desc} drift={live_desc} back_to={after_desc}"
            ));
        }

        // Now hide the pill cleanly with `target` already frontmost (zero flash)
        hide_pill();
        if should_abort_paste(is_cancelled()) {
            return Ok(PasteOutcome::SkippedCancelled);
        }

        // Short settle only; no extra 120ms wait when focus_restore already waited 60ms
        let settle_ms = if focus_restored { 35 } else { 55 };
        std::thread::sleep(std::time::Duration::from_millis(settle_ms));

        // Double-check focus didn't shift during orderOut:
        if frontmost_app_info(app).is_some_and(|a| a.pid != target.pid) {
            let _ = restore_focus_to_pid(app, target.pid);
        }

        if should_abort_paste(is_cancelled()) {
            return Ok(PasteOutcome::SkippedCancelled);
        }

        // HIToolbox keyboard-layout check MUST run on the main thread.
        let plain_layout =
            run_on_main_sync(app, || unsafe { macos_keyboard_is_plain_layout() }).unwrap_or(false);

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
                let mut cb = Clipboard::new()
                    .map_err(|e| format!("Failed to access system clipboard: {e}"))?;
                cb.set_text(text.to_string())
                    .map_err(|e| format!("Failed to copy transcription to clipboard: {e}"))?;
                log_paste_diag(&format!(
                    "[paste] start={start_desc} target=({}, {}, {}) access={has_access} restored={focus_restored} strategy=CopyOnly outcome=CopiedOnly",
                    target.pid, target.bundle_id, target.name
                ));
                Ok(PasteOutcome::CopiedOnly)
            }
            PasteStrategy::TypeUnicode => {
                if let Some(chunks) = typing_chunks_for_text(text) {
                    let typed_ok = unsafe { macos_type_unicode_into_pid(target.pid, &chunks) };
                    if typed_ok {
                        log_paste_diag(&format!(
                            "[paste] start={start_desc} target=({}, {}) restored={focus_restored} strategy=TypeUnicode outcome=TypedUnicode",
                            target.pid, target.bundle_id
                        ));
                        return Ok(PasteOutcome::TypedUnicode);
                    }
                }
                deliver_cmd_v_macos(
                    app,
                    text,
                    restore_clipboard,
                    &start_desc,
                    target.pid,
                    &target.bundle_id,
                )
            }
            PasteStrategy::CmdV => deliver_cmd_v_macos(
                app,
                text,
                restore_clipboard,
                &start_desc,
                target.pid,
                &target.bundle_id,
            ),
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = start_app;
        let mut cb =
            Clipboard::new().map_err(|e| format!("Failed to access system clipboard: {e}"))?;
        let previous = if restore_clipboard {
            cb.get_text().ok()
        } else {
            None
        };
        cb.set_text(text.to_string())
            .map_err(|e| format!("Failed to write transcription to clipboard: {e}"))?;

        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        app.run_on_main_thread(move || {
            let _ = tx.send(simulate_ctrl_v_non_macos());
        })
        .map_err(|e| format!("Failed to schedule paste on main thread: {e}"))?;
        rx.recv()
            .map_err(|_| "Main-thread paste channel closed".to_string())??;

        if let Some(prev) = previous {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(DARWIN_RESTORE_DELAY_MS));
                if let Ok(mut c) = Clipboard::new() {
                    let _ = c.set_text(prev);
                }
            });
        }
        Ok(PasteOutcome::PastedCmdV)
    }
}

#[cfg(target_os = "macos")]
fn deliver_cmd_v_macos(
    app: &tauri::AppHandle,
    text: &str,
    restore_clipboard: bool,
    start_desc: &str,
    live_pid: i32,
    live_bundle: &str,
) -> Result<PasteOutcome, String> {
    let previous = if restore_clipboard {
        Clipboard::new().ok().and_then(|mut c| c.get_text().ok())
    } else {
        None
    };

    // Wait out physically held Shift/Option/Control before writing & posting Cmd+V
    unsafe { macos_wait_for_conflicting_modifiers() };

    let owned = text.to_string();
    let expected_change_count =
        run_on_main_sync(app, move || unsafe { macos_write_transient_pasteboard(&owned) })
            .ok_or_else(|| "Failed to schedule pasteboard write".to_string())??;

    let v_keycode =
        run_on_main_sync(app, || unsafe { macos_resolve_v_keycode() }).unwrap_or(9);

    let post_res = run_on_main_sync(app, move || unsafe { macos_post_cmd_v(v_keycode) })
        .ok_or_else(|| "Failed to schedule Cmd+V on main thread".to_string())?;

    let outcome = match post_res {
        Ok(()) => PasteOutcome::PastedCmdV,
        Err(cg_err) => {
            log_paste_diag(&format!(
                "[paste] CGEvent Cmd+V failed ({cg_err}), trying osascript fallback"
            ));
            osascript_cmd_v_fallback()?;
            PasteOutcome::PastedOsascript
        }
    };

    log_paste_diag(&format!(
        "[paste] start={start_desc} paste=({live_pid}, {live_bundle}) keycode={v_keycode} change_count={expected_change_count} outcome={outcome:?}"
    ));

    if let Some(prev) = previous {
        let app_restore = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(DARWIN_RESTORE_DELAY_MS));
            let current = {
                let (tx, rx) = std::sync::mpsc::channel::<isize>();
                if app_restore
                    .run_on_main_thread(move || {
                        let _ = tx.send(unsafe { macos_pasteboard_change_count() });
                    })
                    .is_ok()
                {
                    rx.recv().unwrap_or(-1)
                } else {
                    -1
                }
            };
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

/// Reliably bring `target_pid` back to the frontmost macOS application and confirm it.
/// Uses `NSRunningApplication.activateWithOptions(2)` first, then falls back to
/// System Events AppleScript if macOS ignored the first activation request.
#[cfg(target_os = "macos")]
fn restore_focus_to_pid(app: &tauri::AppHandle, target_pid: i32) -> bool {
    if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
        return true;
    }

    let _ = run_on_main_sync(app, move || unsafe {
        use std::ffi::c_void;
        #[link(name = "AppKit", kind = "framework")]
        extern "C" {}
        #[link(name = "objc", kind = "dylib")]
        extern "C" {
            fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
            fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
            fn objc_msgSend();
        }
        let send_i32: unsafe extern "C" fn(*mut c_void, *mut c_void, i32) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send_u64_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, u64) -> bool =
            std::mem::transmute(objc_msgSend as *const c_void);

        let cls = objc_getClass(c"NSRunningApplication".as_ptr());
        if cls.is_null() {
            return;
        }
        let running = send_i32(
            cls,
            sel_registerName(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            target_pid,
        );
        if !running.is_null() {
            // NSApplicationActivateIgnoringOtherApps = 1 << 1
            let _ = send_u64_bool(running, sel_registerName(c"activateWithOptions:".as_ptr()), 2);
        }
    });

    for _ in 0..12 {
        if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
            std::thread::sleep(std::time::Duration::from_millis(40));
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // Fallback: AppleScript via System Events reliably activates any running GUI process by PID
    let script = format!(
        "tell application \"System Events\" to set frontmost of first process whose unix id is {target_pid} to true"
    );
    let _ = std::process::Command::new("osascript")
        .args(["-e", &script])
        .status();

    for _ in 0..40 {
        if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
            std::thread::sleep(std::time::Duration::from_millis(60));
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    false
}

#[cfg(target_os = "macos")]
fn osascript_cmd_v_fallback() -> Result<(), String> {
    let status = std::process::Command::new("osascript")
        .args(["-e", "tell application \"System Events\" to key code 9 using command down"])
        .status()
        .map_err(|e| format!("Failed to spawn osascript: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("osascript exited with status {status}"))
    }
}

#[cfg(target_os = "macos")]
unsafe fn macos_cf_string(s: &str) -> *mut std::ffi::c_void {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: bool,
        ) -> *mut c_void;
    }
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    CFStringCreateWithBytes(
        std::ptr::null(),
        s.as_ptr(),
        s.len() as isize,
        K_CF_STRING_ENCODING_UTF8,
        false,
    )
}

#[cfg(target_os = "macos")]
unsafe fn nsstring_to_rust(ns_str: *mut std::ffi::c_void) -> String {
    use std::ffi::{c_char, c_void, CStr};
    if ns_str.is_null() {
        return String::new();
    }
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    let send_cstr: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char =
        std::mem::transmute(objc_msgSend as *const c_void);
    let cptr = send_cstr(ns_str, sel_registerName(c"UTF8String".as_ptr()));
    if cptr.is_null() {
        String::new()
    } else {
        CStr::from_ptr(cptr).to_string_lossy().into_owned()
    }
}

#[cfg(target_os = "macos")]
unsafe fn macos_frontmost_app_info() -> Option<FrontmostAppInfo> {
    use std::ffi::c_void;
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
        fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    let send_0: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const c_void);
    let send_pid: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32 =
        std::mem::transmute(objc_msgSend as *const c_void);

    let ws_cls = objc_getClass(c"NSWorkspace".as_ptr());
    if ws_cls.is_null() {
        return None;
    }
    let ws = send_0(ws_cls, sel_registerName(c"sharedWorkspace".as_ptr()));
    if ws.is_null() {
        return None;
    }
    let app = send_0(ws, sel_registerName(c"frontmostApplication".as_ptr()));
    if app.is_null() {
        return None;
    }
    let pid = send_pid(app, sel_registerName(c"processIdentifier".as_ptr()));
    let bundle_ns = send_0(app, sel_registerName(c"bundleIdentifier".as_ptr()));
    let name_ns = send_0(app, sel_registerName(c"localizedName".as_ptr()));
    Some(FrontmostAppInfo {
        pid,
        bundle_id: nsstring_to_rust(bundle_ns),
        name: nsstring_to_rust(name_ns),
    })
}

#[cfg(target_os = "macos")]
unsafe fn macos_pasteboard_change_count() -> isize {
    use std::ffi::c_void;
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
        fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    let send_0: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const c_void);
    let send_isize: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize =
        std::mem::transmute(objc_msgSend as *const c_void);

    let cls = objc_getClass(c"NSPasteboard".as_ptr());
    if cls.is_null() {
        return -1;
    }
    let pb = send_0(cls, sel_registerName(c"generalPasteboard".as_ptr()));
    if pb.is_null() {
        return -1;
    }
    send_isize(pb, sel_registerName(c"changeCount".as_ptr()))
}

#[cfg(target_os = "macos")]
unsafe fn macos_write_transient_pasteboard(text: &str) -> Result<isize, String> {
    use std::ffi::c_void;
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
        fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    let send_0: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const c_void);
    let send_u64_isize: unsafe extern "C" fn(*mut c_void, *mut c_void, u64) -> isize =
        std::mem::transmute(objc_msgSend as *const c_void);
    let send_1_obj: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const c_void);
    let send_1_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> bool =
        std::mem::transmute(objc_msgSend as *const c_void);
    let send_2_bool: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> bool = std::mem::transmute(objc_msgSend as *const c_void);
    let send_void: unsafe extern "C" fn(*mut c_void, *mut c_void) =
        std::mem::transmute(objc_msgSend as *const c_void);

    let pb_cls = objc_getClass(c"NSPasteboard".as_ptr());
    let item_cls = objc_getClass(c"NSPasteboardItem".as_ptr());
    let data_cls = objc_getClass(c"NSData".as_ptr());
    let arr_cls = objc_getClass(c"NSArray".as_ptr());
    if pb_cls.is_null() || item_cls.is_null() || data_cls.is_null() || arr_cls.is_null() {
        return Err("Missing AppKit pasteboard classes".to_string());
    }

    let pb = send_0(pb_cls, sel_registerName(c"generalPasteboard".as_ptr()));
    // NSPasteboardContentsCurrentHostOnly = 1 (prevents Universal Clipboard sync)
    let change_count = send_u64_isize(
        pb,
        sel_registerName(c"prepareForNewContentsWithOptions:".as_ptr()),
        1,
    );

    let item_alloc = send_0(item_cls, sel_registerName(c"alloc".as_ptr()));
    let item = send_0(item_alloc, sel_registerName(c"init".as_ptr()));
    let empty_data = send_0(data_cls, sel_registerName(c"data".as_ptr()));

    let cf_text = macos_cf_string(text);
    let cf_type_str = macos_cf_string("public.utf8-plain-text");
    let cf_transient = macos_cf_string("org.nspasteboard.TransientType");
    let cf_autogen = macos_cf_string("org.nspasteboard.AutoGeneratedType");

    let ok_str = send_2_bool(
        item,
        sel_registerName(c"setString:forType:".as_ptr()),
        cf_text,
        cf_type_str,
    );
    let _ = send_2_bool(
        item,
        sel_registerName(c"setData:forType:".as_ptr()),
        empty_data,
        cf_transient,
    );
    let _ = send_2_bool(
        item,
        sel_registerName(c"setData:forType:".as_ptr()),
        empty_data,
        cf_autogen,
    );

    let arr = send_1_obj(
        arr_cls,
        sel_registerName(c"arrayWithObject:".as_ptr()),
        item,
    );
    let ok_write = send_1_bool(pb, sel_registerName(c"writeObjects:".as_ptr()), arr);

    send_void(item, sel_registerName(c"release".as_ptr()));
    if !cf_text.is_null() {
        CFRelease(cf_text);
    }
    if !cf_type_str.is_null() {
        CFRelease(cf_type_str);
    }
    if !cf_transient.is_null() {
        CFRelease(cf_transient);
    }
    if !cf_autogen.is_null() {
        CFRelease(cf_autogen);
    }

    if ok_str && ok_write {
        Ok(change_count)
    } else {
        Err("NSPasteboard writeObjects failed".to_string())
    }
}

#[cfg(target_os = "macos")]
unsafe fn macos_keyboard_is_plain_layout() -> bool {
    use std::ffi::c_void;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardInputSource() -> *mut c_void;
        fn TISGetInputSourceProperty(source: *mut c_void, property_key: *const c_void)
            -> *const c_void;
        static kTISPropertyInputSourceType: *const c_void;
        static kTISTypeKeyboardLayout: *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFEqual(cf1: *const c_void, cf2: *const c_void) -> bool;
        fn CFRelease(cf: *const c_void);
    }
    let source = TISCopyCurrentKeyboardInputSource();
    if source.is_null() {
        return false;
    }
    let prop = TISGetInputSourceProperty(source, kTISPropertyInputSourceType);
    let is_plain = !prop.is_null() && CFEqual(prop, kTISTypeKeyboardLayout);
    CFRelease(source);
    is_plain
}

#[cfg(target_os = "macos")]
unsafe fn macos_resolve_v_keycode() -> u16 {
    use std::ffi::c_void;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardInputSource() -> *mut c_void;
        fn TISGetInputSourceProperty(source: *mut c_void, property_key: *const c_void)
            -> *const c_void;
        fn UCKeyTranslate(
            key_layout_ptr: *const u8,
            virtual_key_code: u16,
            key_action: u16,
            modifier_key_state: u32,
            keyboard_type: u32,
            key_translate_options: u32,
            dead_key_state: *mut u32,
            max_string_length: usize,
            actual_string_length: *mut usize,
            unicode_string: *mut u16,
        ) -> i32;
        fn LMGetKbdType() -> u8;
        static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
        fn CFRelease(cf: *const c_void);
    }

    const K_UC_KEY_ACTION_DISPLAY: u16 = 3;
    const K_UC_KEY_TRANSLATE_NO_DEAD_KEYS_BIT: u32 = 1;

    let source = TISCopyCurrentKeyboardInputSource();
    if source.is_null() {
        return 9;
    }
    let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
    if data.is_null() {
        CFRelease(source);
        return 9;
    }
    let layout_ptr = CFDataGetBytePtr(data);
    if layout_ptr.is_null() {
        CFRelease(source);
        return 9;
    }
    let kbd_type = LMGetKbdType() as u32;
    for code in 0u16..128 {
        let mut dead_state = 0u32;
        let mut len = 0usize;
        let mut out = [0u16; 4];
        let status = UCKeyTranslate(
            layout_ptr,
            code,
            K_UC_KEY_ACTION_DISPLAY,
            0,
            kbd_type,
            K_UC_KEY_TRANSLATE_NO_DEAD_KEYS_BIT,
            &mut dead_state,
            out.len(),
            &mut len,
            out.as_mut_ptr(),
        );
        if status == 0 && len == 1 && (out[0] == b'v' as u16 || out[0] == b'V' as u16) {
            CFRelease(source);
            return code;
        }
    }
    CFRelease(source);
    9
}

#[cfg(target_os = "macos")]
unsafe fn macos_wait_for_conflicting_modifiers() {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceFlagsState(state_id: i32) -> u64;
    }
    // kCGEventSourceStateCombinedSessionState = 0
    const K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION: i32 = 0;
    const CONFLICTING_MODIFIERS: u64 = 0x0002_0000 | 0x0004_0000 | 0x0008_0000; // Shift | Ctrl | Option

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(450);
    while (CGEventSourceFlagsState(K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION)
        & CONFLICTING_MODIFIERS)
        != 0
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[cfg(target_os = "macos")]
unsafe fn macos_type_unicode_into_pid(pid: i32, chunks: &[Vec<u16>]) -> bool {
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> *mut c_void;
        fn CGEventSetFlags(event: *mut c_void, flags: u64);
        fn CGEventKeyboardSetUnicodeString(
            event: *mut c_void,
            string_length: usize,
            unicode_string: *const u16,
        );
        fn CGEventPostToPid(pid: i32, event: *mut c_void);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    for chunk in chunks {
        for key_down in [true, false] {
            let ev = CGEventCreateKeyboardEvent(std::ptr::null(), 0, key_down);
            if ev.is_null() {
                return false;
            }
            CGEventSetFlags(ev, 0);
            CGEventKeyboardSetUnicodeString(ev, chunk.len(), chunk.as_ptr());
            CGEventPostToPid(pid, ev);
            CFRelease(ev);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    true
}

#[cfg(target_os = "macos")]
unsafe fn macos_post_cmd_v(v_keycode: u16) -> Result<(), String> {
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> *mut c_void;
        fn CGEventSetFlags(event: *mut c_void, flags: u64);
        fn CGEventPost(tap: u32, event: *mut c_void);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    const K_CG_SESSION_EVENT_TAP: u32 = 1;
    const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;

    let key_down = CGEventCreateKeyboardEvent(std::ptr::null(), v_keycode, true);
    let key_up = CGEventCreateKeyboardEvent(std::ptr::null(), v_keycode, false);
    if key_down.is_null() || key_up.is_null() {
        if !key_down.is_null() {
            CFRelease(key_down);
        }
        if !key_up.is_null() {
            CFRelease(key_up);
        }
        return Err("Failed to create CGEvent for Cmd+V".to_string());
    }

    CGEventSetFlags(key_down, K_CG_EVENT_FLAG_MASK_COMMAND);
    CGEventSetFlags(key_up, K_CG_EVENT_FLAG_MASK_COMMAND);

    CGEventPost(K_CG_SESSION_EVENT_TAP, key_down);
    std::thread::sleep(std::time::Duration::from_millis(8));
    CGEventPost(K_CG_SESSION_EVENT_TAP, key_up);
    std::thread::sleep(std::time::Duration::from_millis(20));

    CFRelease(key_down);
    CFRelease(key_up);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn simulate_ctrl_v_non_macos() -> Result<(), String> {
    use enigo::{Direction, Enigo, Key, Keyboard, Settings};
    let mut enigo =
        Enigo::new(&Settings::default()).map_err(|e| format!("Failed to init Enigo: {e}"))?;
    enigo
        .key(Key::Control, Direction::Press)
        .map_err(|e| format!("Paste modifier press failed: {e}"))?;
    enigo
        .key(Key::Unicode('v'), Direction::Click)
        .map_err(|e| format!("Paste key click failed: {e}"))?;
    enigo
        .key(Key::Control, Direction::Release)
        .map_err(|e| format!("Paste modifier release failed: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_is_typed_browser_matches_chromium_and_channels() {
        assert!(is_typed_browser_bundle("com.google.Chrome"));
        assert!(is_typed_browser_bundle("com.google.Chrome.canary"));
        assert!(is_typed_browser_bundle("com.brave.Browser"));
        assert!(is_typed_browser_bundle("company.thebrowser.Browser"));
        assert!(is_typed_browser_bundle("com.microsoft.edgemac"));
    }

    #[test]
    fn negative_is_typed_browser_rejects_non_chromium_apps() {
        assert!(!is_typed_browser_bundle(""));
        assert!(!is_typed_browser_bundle("com.apple.Notes"));
        assert!(!is_typed_browser_bundle("com.apple.TextEdit"));
        assert!(!is_typed_browser_bundle("com.google.ChromeHelper"));
        assert!(!is_typed_browser_bundle("com.antigravity.app"));
    }

    #[test]
    fn positive_typing_chunks_splits_at_20_and_merges_trailing_char() {
        // 21 chars -> would be [20, 1], merged into [21]
        let s21 = "a".repeat(21);
        let chunks = typing_chunks_for_text(&s21).unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), 21);

        // 45 chars -> [20, 20, 5]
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
        // Non-plain layout or newline falls back to CmdV
        assert_eq!(
            choose_paste_strategy(200, 100, true, "com.google.Chrome", false, "Hello world"),
            PasteStrategy::CmdV
        );
        assert_eq!(
            choose_paste_strategy(200, 100, true, "com.google.Chrome", true, "Hello\nworld"),
            PasteStrategy::CmdV
        );
        // Native / Electron app uses CmdV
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

        // Focus drifted from Antigravity -> Notes: must restore Antigravity
        let d1 = resolve_paste_target(Some(&antigravity), Some(&notes), 93403);
        assert_eq!(d1.target, Some(antigravity.clone()));
        assert!(d1.needs_focus_restore);

        // Focus drifted from Terminal -> Notes: must restore Terminal
        let d2 = resolve_paste_target(Some(&terminal), Some(&notes), 93403);
        assert_eq!(d2.target, Some(terminal));
        assert!(d2.needs_focus_restore);

        // Focus stayed on Notes -> no restore needed
        let d3 = resolve_paste_target(Some(&notes), Some(&notes), 93403);
        assert_eq!(d3.target, Some(notes));
        assert!(!d3.needs_focus_restore);

        // Missing start_app -> uses live external app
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

        // Shortcut pressed while TinySpeech was focused -> CopyOnly (never jump to Notes)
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
}
