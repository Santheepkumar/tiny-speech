use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModifierSide {
    Any,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedShortcut {
    pub alt: Option<ModifierSide>,
    pub ctrl: Option<ModifierSide>,
    pub meta: Option<ModifierSide>,
    pub shift: Option<ModifierSide>,
    pub fn_key: bool,
    /// When `None`, the shortcut is triggered by holding/pressing the standalone modifier itself
    /// (e.g., `RightCmd`, `RightOption`, `Fn`).
    pub key_name: Option<String>,
}

/// Parse and validate a shortcut string such as:
/// - Combos: "Option+Space", "RightOption+Space", "Ctrl+Shift+K"
/// - Standalone side-specific modifiers: "RightCmd", "RightOption", "LeftOption", "RightCtrl", "Fn"
/// - Standalone function keys: "F5", "F8"
/// Rejects bare typing keys ("Space", "a") and paste shortcuts ("Cmd+V", "Ctrl+V").
pub fn validate_shortcut(input: &str) -> Result<ParsedShortcut, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Shortcut cannot be empty".to_string());
    }

    let parts: Vec<String> = trimmed
        .split('+')
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect();

    if parts.is_empty() {
        return Err("Shortcut cannot be empty".to_string());
    }

    let mut parsed = ParsedShortcut {
        alt: None,
        ctrl: None,
        meta: None,
        shift: None,
        fn_key: false,
        key_name: None,
    };

    let mut trigger_key: Option<String> = None;
    for part in &parts {
        match part.as_str() {
            "option" | "alt" => parsed.alt = Some(ModifierSide::Any),
            "leftoption" | "leftalt" | "lalt" | "loption" => parsed.alt = Some(ModifierSide::Left),
            "rightoption" | "rightalt" | "ralt" | "roption" => {
                parsed.alt = Some(ModifierSide::Right)
            }
            "ctrl" | "control" => parsed.ctrl = Some(ModifierSide::Any),
            "leftctrl" | "leftcontrol" | "lctrl" => parsed.ctrl = Some(ModifierSide::Left),
            "rightctrl" | "rightcontrol" | "rctrl" => parsed.ctrl = Some(ModifierSide::Right),
            "cmd" | "command" | "meta" | "super" => parsed.meta = Some(ModifierSide::Any),
            "leftcmd" | "leftcommand" | "leftmeta" | "lcmd" => {
                parsed.meta = Some(ModifierSide::Left)
            }
            "rightcmd" | "rightcommand" | "rightmeta" | "rcmd" => {
                parsed.meta = Some(ModifierSide::Right)
            }
            "shift" => parsed.shift = Some(ModifierSide::Any),
            "leftshift" | "lshift" => parsed.shift = Some(ModifierSide::Left),
            "rightshift" | "rshift" => parsed.shift = Some(ModifierSide::Right),
            "fn" | "globe" => parsed.fn_key = true,
            other => {
                if trigger_key.is_some() {
                    return Err("Shortcut can only have one non-modifier trigger key".to_string());
                }
                if !is_supported_key(other) {
                    return Err(format!("Unsupported key name: '{other}'"));
                }
                trigger_key = Some(other.to_string());
            }
        }
    }

    let has_any_mod = parsed.alt.is_some()
        || parsed.ctrl.is_some()
        || parsed.meta.is_some()
        || parsed.shift.is_some()
        || parsed.fn_key;

    let has_side_specific_or_fn = matches!(
        parsed.alt,
        Some(ModifierSide::Left | ModifierSide::Right)
    ) || matches!(
        parsed.ctrl,
        Some(ModifierSide::Left | ModifierSide::Right)
    ) || matches!(
        parsed.meta,
        Some(ModifierSide::Left | ModifierSide::Right)
    ) || matches!(
        parsed.shift,
        Some(ModifierSide::Left | ModifierSide::Right)
    ) || parsed.fn_key;

    if let Some(ref key) = trigger_key {
        let is_fn_key = key.starts_with('f') && key.len() >= 2;
        if !has_any_mod && !is_fn_key {
            return Err(
                "Typing keys require a modifier (e.g., Option+Space, or use RightCmd / F5)"
                    .to_string(),
            );
        }

        // Guard against Cmd+V / Ctrl+V paste loops
        if key == "v"
            && (parsed.meta.is_some() || parsed.ctrl.is_some())
            && parsed.alt.is_none()
            && parsed.shift.is_none()
        {
            return Err(
                "Cmd+V / Ctrl+V cannot be used as a shortcut (conflicts with auto-paste)"
                    .to_string(),
            );
        }
    } else if !has_side_specific_or_fn {
        return Err(
            "Standalone modifier must specify Left or Right (e.g., RightCmd, RightOption, Fn)"
                .to_string(),
        );
    }

    parsed.key_name = trigger_key;
    Ok(parsed)
}

fn is_supported_key(name: &str) -> bool {
    matches!(
        name,
        "space"
            | "a"
            | "b"
            | "c"
            | "d"
            | "e"
            | "f"
            | "g"
            | "h"
            | "i"
            | "j"
            | "k"
            | "l"
            | "m"
            | "n"
            | "o"
            | "p"
            | "q"
            | "r"
            | "s"
            | "t"
            | "u"
            | "v"
            | "w"
            | "x"
            | "y"
            | "z"
            | "f1"
            | "f2"
            | "f3"
            | "f4"
            | "f5"
            | "f6"
            | "f7"
            | "f8"
            | "f9"
            | "f10"
            | "f11"
            | "f12"
    )
}

#[cfg(target_os = "macos")]
fn macos_keycode(name: &str) -> Option<i64> {
    match name {
        "a" => Some(0),
        "s" => Some(1),
        "d" => Some(2),
        "f" => Some(3),
        "h" => Some(4),
        "g" => Some(5),
        "z" => Some(6),
        "x" => Some(7),
        "c" => Some(8),
        "v" => Some(9),
        "b" => Some(11),
        "q" => Some(12),
        "w" => Some(13),
        "e" => Some(14),
        "r" => Some(15),
        "y" => Some(16),
        "t" => Some(17),
        "o" => Some(31),
        "u" => Some(32),
        "i" => Some(34),
        "p" => Some(35),
        "l" => Some(37),
        "j" => Some(38),
        "k" => Some(40),
        "n" => Some(45),
        "m" => Some(46),
        "space" => Some(49),
        "f1" => Some(122),
        "f2" => Some(120),
        "f3" => Some(99),
        "f4" => Some(118),
        "f5" => Some(96),
        "f6" => Some(97),
        "f7" => Some(98),
        "f8" => Some(100),
        "f9" => Some(101),
        "f10" => Some(109),
        "f11" => Some(103),
        "f12" => Some(111),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub fn spawn_global_hotkey_listener(
    app: &tauri::AppHandle,
    shortcut: Arc<Mutex<ParsedShortcut>>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::time::Instant;

    #[repr(C)]
    struct TapContext {
        shortcut: Arc<Mutex<ParsedShortcut>>,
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

    // macOS modifier keycodes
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
            // If all modifiers of a kind were released, clear both sides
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

    fn mod_matches(
        req: &Option<ModifierSide>,
        flags: u64,
        mask: u64,
        held: &HashSet<i64>,
        left_kc: i64,
        right_kc: i64,
    ) -> bool {
        match req {
            None => true,
            Some(ModifierSide::Any) => (flags & mask) != 0,
            Some(ModifierSide::Left) => (flags & mask) != 0 && held.contains(&left_kc),
            Some(ModifierSide::Right) => (flags & mask) != 0 && held.contains(&right_kc),
        }
    }

    fn all_mods_ok(target: &ParsedShortcut, flags: u64, held: &HashSet<i64>) -> bool {
        mod_matches(&target.alt, flags, MASK_ALT, held, KC_LOPT, KC_ROPT)
            && mod_matches(&target.ctrl, flags, MASK_CTRL, held, KC_LCTRL, KC_RCTRL)
            && mod_matches(&target.meta, flags, MASK_CMD, held, KC_LCMD, KC_RCMD)
            && mod_matches(&target.shift, flags, MASK_SHIFT, held, KC_LSHIFT, KC_RSHIFT)
            && (!target.fn_key || (flags & MASK_FN) != 0)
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
        let Ok(target) = ctx.shortcut.lock().map(|g| g.clone()) else {
            return event;
        };

        let flags = unsafe { CGEventGetFlags(event) };
        let code = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };

        if event_type == K_CG_EVENT_FLAGS_CHANGED {
            update_mod_codes(&mut ctx.held_mod_codes, code, flags);
        }

        let mods_ok = all_mods_ok(&target, flags, &ctx.held_mod_codes);

        // Standalone modifier mode (e.g., RightCmd, RightOption, Fn)
        if target.key_name.is_none() {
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

        let Some(target_code) = target.key_name.as_deref().and_then(macos_keycode) else {
            return event;
        };

        match event_type {
            K_CG_EVENT_KEY_DOWN => {
                let is_repeat =
                    unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_AUTOREPEAT) } != 0;
                if !is_repeat && !ctx.combo_active && code == target_code && mods_ok {
                    ctx.combo_active = true;
                    ctx.down_at = Some(Instant::now());
                    (ctx.on_down)();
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

    std::thread::spawn(move || loop {
        if crate::paste::check_accessibility_permission() {
            let shortcut_c = Arc::clone(&shortcut);
            let on_down_c = Arc::clone(&on_down);
            let on_up_c = Arc::clone(&on_up);

            let _ = app_handle.run_on_main_thread(move || {
                let ctx = Box::new(TapContext {
                    shortcut: shortcut_c,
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
        std::thread::sleep(std::time::Duration::from_secs(2));
    });
}

#[cfg(not(target_os = "macos"))]
pub fn spawn_global_hotkey_listener(
    _app: &tauri::AppHandle,
    shortcut: Arc<Mutex<ParsedShortcut>>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    use rdev::{EventType, Key};
    use std::collections::HashSet;
    use std::time::Instant;

    fn rdev_key(name: &str) -> Option<Key> {
        match name {
            "space" => Some(Key::Space),
            "a" => Some(Key::KeyA),
            "b" => Some(Key::KeyB),
            "c" => Some(Key::KeyC),
            "d" => Some(Key::KeyD),
            "e" => Some(Key::KeyE),
            "f" => Some(Key::KeyF),
            "g" => Some(Key::KeyG),
            "h" => Some(Key::KeyH),
            "i" => Some(Key::KeyI),
            "j" => Some(Key::KeyJ),
            "k" => Some(Key::KeyK),
            "l" => Some(Key::KeyL),
            "m" => Some(Key::KeyM),
            "n" => Some(Key::KeyN),
            "o" => Some(Key::KeyO),
            "p" => Some(Key::KeyP),
            "q" => Some(Key::KeyQ),
            "r" => Some(Key::KeyR),
            "s" => Some(Key::KeyS),
            "t" => Some(Key::KeyT),
            "u" => Some(Key::KeyU),
            "v" => Some(Key::KeyV),
            "w" => Some(Key::KeyW),
            "x" => Some(Key::KeyX),
            "y" => Some(Key::KeyY),
            "z" => Some(Key::KeyZ),
            "f1" => Some(Key::F1),
            "f2" => Some(Key::F2),
            "f3" => Some(Key::F3),
            "f4" => Some(Key::F4),
            "f5" => Some(Key::F5),
            "f6" => Some(Key::F6),
            "f7" => Some(Key::F7),
            "f8" => Some(Key::F8),
            "f9" => Some(Key::F9),
            "f10" => Some(Key::F10),
            "f11" => Some(Key::F11),
            "f12" => Some(Key::F12),
            _ => None,
        }
    }

    fn side_ok(req: &Option<ModifierSide>, pressed: &HashSet<Key>, left: Key, right: Key) -> bool {
        match req {
            None => true,
            Some(ModifierSide::Any) => pressed.contains(&left) || pressed.contains(&right),
            Some(ModifierSide::Left) => pressed.contains(&left),
            Some(ModifierSide::Right) => pressed.contains(&right),
        }
    }

    fn mods_ok(pressed: &HashSet<Key>, p: &ParsedShortcut) -> bool {
        side_ok(&p.alt, pressed, Key::Alt, Key::AltGr)
            && side_ok(&p.ctrl, pressed, Key::ControlLeft, Key::ControlRight)
            && side_ok(&p.meta, pressed, Key::MetaLeft, Key::MetaRight)
            && side_ok(&p.shift, pressed, Key::ShiftLeft, Key::ShiftRight)
    }

    let on_down = Arc::new(on_down);
    let on_up = Arc::new(on_up);

    std::thread::spawn(move || {
        let mut pressed: HashSet<Key> = HashSet::new();
        let mut combo_active = false;
        let mut down_at: Option<Instant> = None;

        let callback = move |event: rdev::Event| {
            let Ok(target) = shortcut.lock().map(|g| g.clone()) else {
                return;
            };
            match event.event_type {
                EventType::KeyPress(k) => {
                    let newly_pressed = pressed.insert(k);
                    let trigger_ok = match target.key_name.as_deref().and_then(rdev_key) {
                        Some(tk) => k == tk,
                        None => true,
                    };
                    if !combo_active && newly_pressed && trigger_ok && mods_ok(&pressed, &target) {
                        combo_active = true;
                        down_at = Some(Instant::now());
                        on_down();
                    }
                }
                EventType::KeyRelease(k) => {
                    pressed.remove(&k);
                    let key_released = target
                        .key_name
                        .as_deref()
                        .and_then(rdev_key)
                        .map(|tk| k == tk)
                        .unwrap_or(false);
                    if combo_active && (key_released || !mods_ok(&pressed, &target)) {
                        combo_active = false;
                        let held_long = down_at.map(|t| t.elapsed().as_millis() >= 280).unwrap_or(false);
                        down_at = None;
                        on_up(held_long);
                    }
                }
                _ => {}
            }
        };

        if let Err(err) = rdev::listen(callback) {
            eprintln!("Global hotkey listener stopped: {err:?}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_parses_standard_shortcuts() {
        let p = validate_shortcut("Option+Space").unwrap();
        assert_eq!(p.alt, Some(ModifierSide::Any));
        assert_eq!(p.key_name.as_deref(), Some("space"));

        let p2 = validate_shortcut("Ctrl+Shift+K").unwrap();
        assert_eq!(p2.ctrl, Some(ModifierSide::Any));
        assert_eq!(p2.shift, Some(ModifierSide::Any));
        assert_eq!(p2.key_name.as_deref(), Some("k"));
    }

    #[test]
    fn positive_parses_standalone_right_modifiers_and_function_keys() {
        let rcmd = validate_shortcut("RightCmd").unwrap();
        assert_eq!(rcmd.meta, Some(ModifierSide::Right));
        assert_eq!(rcmd.key_name, None);

        let ropt = validate_shortcut("RightOption").unwrap();
        assert_eq!(ropt.alt, Some(ModifierSide::Right));
        assert_eq!(ropt.key_name, None);

        let fn_key = validate_shortcut("Fn").unwrap();
        assert!(fn_key.fn_key);
        assert_eq!(fn_key.key_name, None);

        let f5 = validate_shortcut("F5").unwrap();
        assert_eq!(f5.key_name.as_deref(), Some("f5"));

        let combo = validate_shortcut("RightOption+Space").unwrap();
        assert_eq!(combo.alt, Some(ModifierSide::Right));
        assert_eq!(combo.key_name.as_deref(), Some("space"));
    }

    #[test]
    fn negative_rejects_empty_bare_keys_generic_standalone_mod_and_paste_loops() {
        assert!(validate_shortcut("").is_err());
        assert!(validate_shortcut("Space").is_err());
        assert!(validate_shortcut("a").is_err());
        // Generic modifier alone is rejected; must specify Left/Right
        assert!(validate_shortcut("Option").is_err());
        assert!(validate_shortcut("Cmd").is_err());
        assert!(validate_shortcut("Cmd+V").is_err());
        assert!(validate_shortcut("Ctrl+V").is_err());
        assert!(validate_shortcut("Option+UnknownKey99").is_err());
    }
}
