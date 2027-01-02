use crate::hotkey::{ShortcutMask, TriggerKey};
use crate::paste::FrontmostAppInfo;
use crate::platform::PasteChordKind;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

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

pub fn configure_overlay_window(pill: &tauri::WebviewWindow) {
    if let Ok(ns_win) = pill.ns_window() {
        extern "C" {
            fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
            fn objc_msgSend();
        }
        unsafe {
            let send_u64: unsafe extern "C" fn(*mut c_void, *mut c_void, u64) =
                std::mem::transmute(objc_msgSend as *const c_void);
            // NSWindowCollectionBehaviorCanJoinAllSpaces (1) | FullScreenAuxiliary (256)
            send_u64(
                ns_win,
                sel_registerName(c"setCollectionBehavior:".as_ptr()),
                257,
            );
            let send_i64: unsafe extern "C" fn(*mut c_void, *mut c_void, i64) =
                std::mem::transmute(objc_msgSend as *const c_void);
            send_i64(ns_win, sel_registerName(c"setLevel:".as_ptr()), 25);
            let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, bool) =
                std::mem::transmute(objc_msgSend as *const c_void);
            send_bool(
                ns_win,
                sel_registerName(c"setHidesOnDeactivate:".as_ptr()),
                false,
            );
        }
    }
}

pub fn set_overlay_visible(app: &tauri::AppHandle, pill: &tauri::WebviewWindow, visible: bool) {
    if let Ok(ns_win) = pill.ns_window() {
        let win_addr = ns_win as usize;
        let _ = app.run_on_main_thread(move || {
            extern "C" {
                fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
                fn objc_msgSend();
            }
            unsafe {
                let ptr = win_addr as *mut c_void;
                if visible {
                    let send_0: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                        std::mem::transmute(objc_msgSend as *const c_void);
                    send_0(ptr, sel_registerName(c"orderFrontRegardless".as_ptr()));
                } else {
                    let send_1: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
                        std::mem::transmute(objc_msgSend as *const c_void);
                    send_1(ptr, sel_registerName(c"orderOut:".as_ptr()), std::ptr::null_mut());
                }
            }
        });
    }
}

pub fn frontmost_app_info(app: &tauri::AppHandle) -> Option<FrontmostAppInfo> {
    run_on_main_sync(app, || unsafe { macos_frontmost_app_info() }).flatten()
}

pub fn check_input_permission() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
    }
    unsafe { AXIsProcessTrusted() }
}

pub fn request_input_permission(app: &tauri::AppHandle) -> bool {
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let _ = app.run_on_main_thread(move || {
        let _ = tx.send(request_accessibility_permission_main());
    });
    let trusted = rx.recv().unwrap_or(false);
    if !trusted {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
    trusted
}

fn request_accessibility_permission_main() -> bool {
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

pub fn restore_focus_to_pid(app: &tauri::AppHandle, target_pid: i32) -> bool {
    if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
        return true;
    }

    let _ = run_on_main_sync(app, move || unsafe {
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

pub fn keyboard_is_plain_layout(app: &tauri::AppHandle) -> bool {
    run_on_main_sync(app, || unsafe { macos_keyboard_is_plain_layout() }).unwrap_or(false)
}

pub fn wait_for_conflicting_modifiers() {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceFlagsState(state_id: i32) -> u64;
    }
    const K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION: i32 = 0;
    const CONFLICTING_MODIFIERS: u64 = 0x0002_0000 | 0x0004_0000 | 0x0008_0000;

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(450);
    unsafe {
        while (CGEventSourceFlagsState(K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION)
            & CONFLICTING_MODIFIERS)
            != 0
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}

pub fn write_clipboard_transient(app: &tauri::AppHandle, text: &str) -> Result<isize, String> {
    let owned = text.to_string();
    run_on_main_sync(app, move || unsafe { macos_write_transient_pasteboard(&owned) })
        .ok_or_else(|| "Failed to schedule pasteboard write".to_string())?
}

pub fn clipboard_change_count(app: &tauri::AppHandle) -> isize {
    run_on_main_sync(app, || unsafe { macos_pasteboard_change_count() }).unwrap_or(-1)
}

pub fn send_paste_chord(app: &tauri::AppHandle) -> Result<PasteChordKind, String> {
    let v_keycode = run_on_main_sync(app, || unsafe { macos_resolve_v_keycode() }).unwrap_or(9);
    let post_res = run_on_main_sync(app, move || unsafe { macos_post_cmd_v(v_keycode) })
        .ok_or_else(|| "Failed to schedule Cmd+V on main thread".to_string())?;
    match post_res {
        Ok(()) => Ok(PasteChordKind::CmdV),
        Err(cg_err) => {
            crate::paste::log_paste_diag(&format!(
                "[paste] CGEvent Cmd+V failed ({cg_err}), trying osascript fallback"
            ));
            osascript_cmd_v_fallback()?;
            Ok(PasteChordKind::Osascript)
        }
    }
}

pub fn type_unicode_into_pid(pid: i32, chunks: &[Vec<u16>]) -> bool {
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

    unsafe {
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
    }
    true
}

fn macos_keycode_for_trigger(key: TriggerKey) -> Option<i64> {
    match key {
        TriggerKey::None => None,
        TriggerKey::A => Some(0),
        TriggerKey::S => Some(1),
        TriggerKey::D => Some(2),
        TriggerKey::F => Some(3),
        TriggerKey::H => Some(4),
        TriggerKey::G => Some(5),
        TriggerKey::Z => Some(6),
        TriggerKey::X => Some(7),
        TriggerKey::C => Some(8),
        TriggerKey::V => Some(9),
        TriggerKey::B => Some(11),
        TriggerKey::Q => Some(12),
        TriggerKey::W => Some(13),
        TriggerKey::E => Some(14),
        TriggerKey::R => Some(15),
        TriggerKey::Y => Some(16),
        TriggerKey::T => Some(17),
        TriggerKey::O => Some(31),
        TriggerKey::U => Some(32),
        TriggerKey::I => Some(34),
        TriggerKey::P => Some(35),
        TriggerKey::L => Some(37),
        TriggerKey::J => Some(38),
        TriggerKey::K => Some(40),
        TriggerKey::N => Some(45),
        TriggerKey::M => Some(46),
        TriggerKey::Space => Some(49),
        TriggerKey::F1 => Some(122),
        TriggerKey::F2 => Some(120),
        TriggerKey::F3 => Some(99),
        TriggerKey::F4 => Some(118),
        TriggerKey::F5 => Some(96),
        TriggerKey::F6 => Some(97),
        TriggerKey::F7 => Some(98),
        TriggerKey::F8 => Some(100),
        TriggerKey::F9 => Some(101),
        TriggerKey::F10 => Some(109),
        TriggerKey::F11 => Some(103),
        TriggerKey::F12 => Some(111),
    }
}

pub fn spawn_global_hotkey_listener(
    app: &tauri::AppHandle,
    shortcut_mask: Arc<AtomicU64>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    #[repr(C)]
    struct TapContext {
        shortcut_mask: Arc<AtomicU64>,
        on_down: Arc<dyn Fn() + Send + Sync>,
        on_up: Arc<dyn Fn(bool) + Send + Sync>,
        combo_active: bool,
        down_at: Option<Instant>,
        held_mod_codes: HashSet<i64>,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events_of_interest: u64,
            callback: extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void,
            user_info: *mut c_void,
        ) -> *mut c_void;
        fn CGEventTapEnable(tap: *mut c_void, enable: bool);
        fn CGEventGetFlags(event: *mut c_void) -> u64;
        fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFMachPortCreateRunLoopSource(
            allocator: *const c_void,
            port: *mut c_void,
            order: isize,
        ) -> *mut c_void;
        fn CFRunLoopGetMain() -> *mut c_void;
        fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
        static kCFRunLoopCommonModes: *const c_void;
    }

    const K_CG_SESSION_EVENT_TAP: u32 = 1;
    const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_TAP_OPTION_LISTEN_ONLY: u32 = 1;
    const K_CG_EVENT_KEY_DOWN: u32 = 10;
    const K_CG_EVENT_KEY_UP: u32 = 11;
    const K_CG_EVENT_FLAGS_CHANGED: u32 = 12;
    const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFFFFFE;
    const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
    const K_CG_KEYBOARD_EVENT_AUTOREPEAT: u32 = 8;

    const MASK_SHIFT: u64 = 0x0002_0000;
    const MASK_CTRL: u64 = 0x0004_0000;
    const MASK_ALT: u64 = 0x0008_0000;
    const MASK_CMD: u64 = 0x0010_0000;
    const MASK_FN: u64 = 0x0080_0000;

    const KC_LCMD: i64 = 55;
    const KC_RCMD: i64 = 54;
    const KC_LSHIFT: i64 = 56;
    const KC_RSHIFT: i64 = 60;
    const KC_LOPT: i64 = 58;
    const KC_ROPT: i64 = 61;
    const KC_LCTRL: i64 = 59;
    const KC_RCTRL: i64 = 62;
    const KC_FN: i64 = 63;

    fn update_mod_codes(held: &mut HashSet<i64>, code: i64, flags: u64) {
        let down = match code {
            KC_LCMD | KC_RCMD => (flags & MASK_CMD) != 0,
            KC_LOPT | KC_ROPT => (flags & MASK_ALT) != 0,
            KC_LCTRL | KC_RCTRL => (flags & MASK_CTRL) != 0,
            KC_LSHIFT | KC_RSHIFT => (flags & MASK_SHIFT) != 0,
            KC_FN => (flags & MASK_FN) != 0,
            _ => return,
        };
        if down {
            held.insert(code);
        } else {
            held.remove(&code);
            if (flags & MASK_CMD) == 0 {
                held.remove(&KC_LCMD);
                held.remove(&KC_RCMD);
            }
            if (flags & MASK_ALT) == 0 {
                held.remove(&KC_LOPT);
                held.remove(&KC_ROPT);
            }
            if (flags & MASK_CTRL) == 0 {
                held.remove(&KC_LCTRL);
                held.remove(&KC_RCTRL);
            }
            if (flags & MASK_SHIFT) == 0 {
                held.remove(&KC_LSHIFT);
                held.remove(&KC_RSHIFT);
            }
            if (flags & MASK_FN) == 0 {
                held.remove(&KC_FN);
            }
        }
    }

    fn mask_matches(target: ShortcutMask, flags: u64, held: &HashSet<i64>) -> bool {
        let alt_down = (flags & MASK_ALT) != 0;
        let ctrl_down = (flags & MASK_CTRL) != 0;
        let cmd_down = (flags & MASK_CMD) != 0;
        let shift_down = (flags & MASK_SHIFT) != 0;
        let fn_down = (flags & MASK_FN) != 0;

        let left_alt = alt_down && held.contains(&KC_LOPT);
        let right_alt = alt_down && held.contains(&KC_ROPT);
        let left_ctrl = ctrl_down && held.contains(&KC_LCTRL);
        let right_ctrl = ctrl_down && held.contains(&KC_RCTRL);
        let left_meta = cmd_down && held.contains(&KC_LCMD);
        let right_meta = cmd_down && held.contains(&KC_RCMD);
        let left_shift = shift_down && held.contains(&KC_LSHIFT);
        let right_shift = shift_down && held.contains(&KC_RSHIFT);

        target.matches_modifiers(
            left_alt,
            right_alt,
            left_ctrl,
            right_ctrl,
            left_meta,
            right_meta,
            left_shift,
            right_shift,
            fn_down,
        )
    }

    extern "C" fn tap_callback(
        proxy: *mut c_void,
        event_type: u32,
        event: *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void {
        if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT {
            unsafe { CGEventTapEnable(proxy, true) };
            return event;
        }
        if user_info.is_null() || event.is_null() {
            return event;
        }
        let ctx = unsafe { &mut *(user_info as *mut TapContext) };

        // Lock-free, zero-allocation load of the active shortcut mask
        let target = ShortcutMask::from_u64(ctx.shortcut_mask.load(Ordering::Relaxed));
        if !target.is_valid() {
            return event;
        }

        let flags = unsafe { CGEventGetFlags(event) };
        let code = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };

        if event_type == K_CG_EVENT_FLAGS_CHANGED {
            update_mod_codes(&mut ctx.held_mod_codes, code, flags);
        }

        let mods_ok = mask_matches(target, flags, &ctx.held_mod_codes);

        // Standalone modifier mode (e.g., RightCmd, RightOption, Fn)
        let trigger = target.trigger_key();
        if trigger == TriggerKey::None {
            if event_type == K_CG_EVENT_FLAGS_CHANGED {
                if !ctx.combo_active && mods_ok {
                    ctx.combo_active = true;
                    ctx.down_at = Some(Instant::now());
                    (ctx.on_down)();
                } else if ctx.combo_active && !mods_ok {
                    ctx.combo_active = false;
                    let held_long = ctx.down_at.map(|t| t.elapsed().as_millis() >= 280).unwrap_or(false);
                    ctx.down_at = None;
                    (ctx.on_up)(held_long);
                }
            }
            return event;
        }

        let Some(target_code) = macos_keycode_for_trigger(trigger) else {
            return event;
        };

        match event_type {
            K_CG_EVENT_KEY_DOWN => {
                if !ctx.combo_active && code == target_code && mods_ok {
                    let is_repeat =
                        unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_AUTOREPEAT) }
                            != 0;
                    if !is_repeat {
                        ctx.combo_active = true;
                        ctx.down_at = Some(Instant::now());
                        (ctx.on_down)();
                    }
                }
            }
            K_CG_EVENT_KEY_UP => {
                if ctx.combo_active && code == target_code {
                    ctx.combo_active = false;
                    let held_long = ctx.down_at.map(|t| t.elapsed().as_millis() >= 280).unwrap_or(false);
                    ctx.down_at = None;
                    (ctx.on_up)(held_long);
                }
            }
            K_CG_EVENT_FLAGS_CHANGED => {
                if ctx.combo_active && !mods_ok {
                    ctx.combo_active = false;
                    let held_long = ctx.down_at.map(|t| t.elapsed().as_millis() >= 280).unwrap_or(false);
                    ctx.down_at = None;
                    (ctx.on_up)(held_long);
                }
            }
            _ => {}
        }

        event
    }

    let on_down = Arc::new(on_down);
    let on_up = Arc::new(on_up);
    let app_handle = app.clone();

    std::thread::spawn(move || {
        let mut backoff_secs = 2u64;
        loop {
            if check_input_permission() {
                let mask_c = Arc::clone(&shortcut_mask);
                let on_down_c = Arc::clone(&on_down);
                let on_up_c = Arc::clone(&on_up);

                let _ = app_handle.run_on_main_thread(move || {
                    let ctx = Box::new(TapContext {
                        shortcut_mask: mask_c,
                        on_down: on_down_c,
                        on_up: on_up_c,
                        combo_active: false,
                        down_at: None,
                        held_mod_codes: HashSet::new(),
                    });
                    let ctx_ptr = Box::into_raw(ctx) as *mut c_void;
                    let mask = (1u64 << K_CG_EVENT_KEY_DOWN)
                        | (1u64 << K_CG_EVENT_KEY_UP)
                        | (1u64 << K_CG_EVENT_FLAGS_CHANGED);

                    unsafe {
                        let tap = CGEventTapCreate(
                            K_CG_SESSION_EVENT_TAP,
                            K_CG_HEAD_INSERT_EVENT_TAP,
                            K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
                            mask,
                            tap_callback,
                            ctx_ptr,
                        );
                        if !tap.is_null() {
                            let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
                            let main_rl = CFRunLoopGetMain();
                            CFRunLoopAddSource(main_rl, source, kCFRunLoopCommonModes);
                            CGEventTapEnable(tap, true);
                        } else {
                            drop(Box::from_raw(ctx_ptr as *mut TapContext));
                        }
                    }
                });
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(backoff_secs));
            backoff_secs = (backoff_secs * 2).min(10);
        }
    });
}

fn osascript_cmd_v_fallback() -> Result<(), String> {
    let status = std::process::Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to key code 9 using command down",
        ])
        .status()
        .map_err(|e| format!("Failed to spawn osascript: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("osascript exited with status {status}"))
    }
}

unsafe fn macos_cf_string(s: &str) -> *mut c_void {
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

unsafe fn nsstring_to_rust(ns_str: *mut c_void) -> String {
    use std::ffi::{c_char, CStr};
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

unsafe fn macos_frontmost_app_info() -> Option<FrontmostAppInfo> {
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

unsafe fn macos_pasteboard_change_count() -> isize {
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

unsafe fn macos_write_transient_pasteboard(text: &str) -> Result<isize, String> {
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

    let arr = send_1_obj(arr_cls, sel_registerName(c"arrayWithObject:".as_ptr()), item);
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

unsafe fn macos_keyboard_is_plain_layout() -> bool {
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardInputSource() -> *mut c_void;
        fn TISGetInputSourceProperty(
            source: *mut c_void,
            property_key: *const c_void,
        ) -> *const c_void;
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

unsafe fn macos_resolve_v_keycode() -> u16 {
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardInputSource() -> *mut c_void;
        fn TISGetInputSourceProperty(
            source: *mut c_void,
            property_key: *const c_void,
        ) -> *const c_void;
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

unsafe fn macos_post_cmd_v(v_keycode: u16) -> Result<(), String> {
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
