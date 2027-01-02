use crate::hotkey::{ShortcutMask, TriggerKey};
use crate::paste::FrontmostAppInfo;
use crate::platform::{current_display_server, is_linux_terminal_class, DisplayServer, PasteChordKind};
use arboard::Clipboard;
use enigo::{Direction, Enigo, Key as EnigoKey, Keyboard, Settings};
use rdev::{EventType, Key as RdevKey};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Window};

pub fn configure_overlay_window(pill: &tauri::WebviewWindow) {
    let _ = pill.set_skip_taskbar(true);
    let _ = pill.set_always_on_top(true);
}

pub fn set_overlay_visible(_app: &tauri::AppHandle, pill: &tauri::WebviewWindow, visible: bool) {
    if visible {
        let _ = pill.show();
    } else {
        let _ = pill.hide();
    }
}

pub fn frontmost_app_info(_app: &tauri::AppHandle) -> Option<FrontmostAppInfo> {
    if current_display_server() != DisplayServer::LinuxX11 {
        return None;
    }
    x11_active_window_info()
}

fn x11_active_window_info() -> Option<FrontmostAppInfo> {
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen_num)?.root;
    let active_atom = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok()?.reply().ok()?.atom;
    let pid_atom = conn.intern_atom(false, b"_NET_WM_PID").ok()?.reply().ok()?.atom;

    let prop = conn
        .get_property(false, root, active_atom, AtomEnum::WINDOW, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let win = prop.value32()?.next()?;
    if win == 0 {
        return None;
    }

    let pid_prop = conn
        .get_property(false, win, pid_atom, AtomEnum::CARDINAL, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let pid = pid_prop.value32().and_then(|mut it| it.next()).unwrap_or(0) as i32;

    let class_prop = conn
        .get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)
        .ok()?
        .reply()
        .ok()?;
    let wm_class = String::from_utf8_lossy(&class_prop.value)
        .split('\0')
        .filter(|s| !s.is_empty())
        .last()
        .unwrap_or("")
        .to_string();

    Some(FrontmostAppInfo {
        pid,
        bundle_id: wm_class.clone(),
        name: wm_class,
    })
}

pub fn restore_focus_to_pid(app: &tauri::AppHandle, target_pid: i32) -> bool {
    if current_display_server() != DisplayServer::LinuxX11 {
        return false;
    }
    if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
        return true;
    }
    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return false;
    };
    let Some(root) = conn.setup().roots.get(screen_num).map(|s| s.root) else {
        return false;
    };
    let Ok(pid_atom) = conn.intern_atom(false, b"_NET_WM_PID").and_then(|c| Ok(c.reply())) else {
        return false;
    };
    let Ok(pid_atom) = pid_atom else {
        return false;
    };
    let Ok(active_atom) = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").and_then(|c| Ok(c.reply())) else {
        return false;
    };
    let Ok(active_atom) = active_atom else {
        return false;
    };
    let Ok(tree) = conn.query_tree(root).and_then(|c| Ok(c.reply())) else {
        return false;
    };
    let Ok(tree) = tree else {
        return false;
    };

    let mut target_win: Option<Window> = None;
    for win in tree.children {
        if let Ok(Ok(prop)) = conn.get_property(false, win, pid_atom.atom, AtomEnum::CARDINAL, 0, 1).map(|c| c.reply()) {
            if let Some(pid) = prop.value32().and_then(|mut it| it.next()) {
                if pid as i32 == target_pid {
                    target_win = Some(win);
                    break;
                }
            }
        }
    }

    let Some(win) = target_win else {
        return false;
    };

    let event = ClientMessageEvent::new(32, win, active_atom.atom, [2, 0, 0, 0, 0]);
    let _ = conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    );
    let _ = conn.flush();
    std::thread::sleep(std::time::Duration::from_millis(45));
    true
}

pub fn wait_for_conflicting_modifiers() {
    if current_display_server() != DisplayServer::LinuxX11 {
        return;
    }
    // Brief settle on X11 so physical modifier release events propagate before synthetic Ctrl+V
    std::thread::sleep(std::time::Duration::from_millis(45));
}

pub fn write_clipboard_transient(_app: &tauri::AppHandle, text: &str) -> Result<isize, String> {
    let mut cb = Clipboard::new().map_err(|e| format!("Failed to access system clipboard: {e}"))?;
    cb.set_text(text.to_string())
        .map_err(|e| format!("Failed to write transcription to clipboard: {e}"))?;
    Ok(0)
}

pub fn clipboard_change_count(_app: &tauri::AppHandle) -> isize {
    0
}

pub fn send_paste_chord(
    app: &tauri::AppHandle,
    target_bundle_or_class: &str,
) -> Result<PasteChordKind, String> {
    if current_display_server() == DisplayServer::LinuxWayland {
        return Err("Auto-paste requires X11 or XDG RemoteDesktop portal on Wayland".to_string());
    }

    let use_shift = is_linux_terminal_class(target_bundle_or_class);
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    app.run_on_main_thread(move || {
        let res = (|| -> Result<(), String> {
            let mut enigo =
                Enigo::new(&Settings::default()).map_err(|e| format!("Failed to init Enigo: {e}"))?;
            enigo
                .key(EnigoKey::Control, Direction::Press)
                .map_err(|e| format!("Paste Ctrl press failed: {e}"))?;
            if use_shift {
                enigo
                    .key(EnigoKey::Shift, Direction::Press)
                    .map_err(|e| format!("Paste Shift press failed: {e}"))?;
            }
            enigo
                .key(EnigoKey::Unicode('v'), Direction::Click)
                .map_err(|e| format!("Paste key click failed: {e}"))?;
            if use_shift {
                enigo
                    .key(EnigoKey::Shift, Direction::Release)
                    .map_err(|e| format!("Paste Shift release failed: {e}"))?;
            }
            enigo
                .key(EnigoKey::Control, Direction::Release)
                .map_err(|e| format!("Paste Ctrl release failed: {e}"))?;
            Ok(())
        })();
        let _ = tx.send(res);
    })
    .map_err(|e| format!("Failed to schedule Linux paste on main thread: {e}"))?;

    rx.recv()
        .map_err(|_| "Main-thread paste channel closed".to_string())??;

    Ok(if use_shift {
        PasteChordKind::CtrlShiftV
    } else {
        PasteChordKind::CtrlV
    })
}

fn rdev_key_for_trigger(key: TriggerKey) -> Option<RdevKey> {
    match key {
        TriggerKey::None => None,
        TriggerKey::Space => Some(RdevKey::Space),
        TriggerKey::A => Some(RdevKey::KeyA),
        TriggerKey::B => Some(RdevKey::KeyB),
        TriggerKey::C => Some(RdevKey::KeyC),
        TriggerKey::D => Some(RdevKey::KeyD),
        TriggerKey::E => Some(RdevKey::KeyE),
        TriggerKey::F => Some(RdevKey::KeyF),
        TriggerKey::G => Some(RdevKey::KeyG),
        TriggerKey::H => Some(RdevKey::KeyH),
        TriggerKey::I => Some(RdevKey::KeyI),
        TriggerKey::J => Some(RdevKey::KeyJ),
        TriggerKey::K => Some(RdevKey::KeyK),
        TriggerKey::L => Some(RdevKey::KeyL),
        TriggerKey::M => Some(RdevKey::KeyM),
        TriggerKey::N => Some(RdevKey::KeyN),
        TriggerKey::O => Some(RdevKey::KeyO),
        TriggerKey::P => Some(RdevKey::KeyP),
        TriggerKey::Q => Some(RdevKey::KeyQ),
        TriggerKey::R => Some(RdevKey::KeyR),
        TriggerKey::S => Some(RdevKey::KeyS),
        TriggerKey::T => Some(RdevKey::KeyT),
        TriggerKey::U => Some(RdevKey::KeyU),
        TriggerKey::V => Some(RdevKey::KeyV),
        TriggerKey::W => Some(RdevKey::KeyW),
        TriggerKey::X => Some(RdevKey::KeyX),
        TriggerKey::Y => Some(RdevKey::KeyY),
        TriggerKey::Z => Some(RdevKey::KeyZ),
        TriggerKey::F1 => Some(RdevKey::F1),
        TriggerKey::F2 => Some(RdevKey::F2),
        TriggerKey::F3 => Some(RdevKey::F3),
        TriggerKey::F4 => Some(RdevKey::F4),
        TriggerKey::F5 => Some(RdevKey::F5),
        TriggerKey::F6 => Some(RdevKey::F6),
        TriggerKey::F7 => Some(RdevKey::F7),
        TriggerKey::F8 => Some(RdevKey::F8),
        TriggerKey::F9 => Some(RdevKey::F9),
        TriggerKey::F10 => Some(RdevKey::F10),
        TriggerKey::F11 => Some(RdevKey::F11),
        TriggerKey::F12 => Some(RdevKey::F12),
    }
}

pub fn spawn_global_hotkey_listener(
    _app: &tauri::AppHandle,
    shortcut_mask: Arc<AtomicU64>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    if current_display_server() == DisplayServer::LinuxWayland {
        crate::paste::log_paste_diag(
            "[hotkey] Wayland session detected: global X11 keyboard sniffing is restricted by the compositor",
        );
    }

    let on_down = Arc::new(on_down);
    let on_up = Arc::new(on_up);

    std::thread::spawn(move || {
        let mut pressed: HashSet<RdevKey> = HashSet::new();
        let mut combo_active = false;
        let mut down_at: Option<Instant> = None;

        let callback = move |event: rdev::Event| {
            let target = ShortcutMask::from_u64(shortcut_mask.load(Ordering::Relaxed));
            if !target.is_valid() {
                return;
            }
            match event.event_type {
                EventType::KeyPress(k) => {
                    let newly_pressed = pressed.insert(k);
                    let mods_ok = target.matches_modifiers(
                        pressed.contains(&RdevKey::Alt),
                        pressed.contains(&RdevKey::AltGr),
                        pressed.contains(&RdevKey::ControlLeft),
                        pressed.contains(&RdevKey::ControlRight),
                        pressed.contains(&RdevKey::MetaLeft),
                        pressed.contains(&RdevKey::MetaRight),
                        pressed.contains(&RdevKey::ShiftLeft),
                        pressed.contains(&RdevKey::ShiftRight),
                        false,
                    );
                    let trigger_ok = match rdev_key_for_trigger(target.trigger_key()) {
                        Some(tk) => k == tk,
                        None => true,
                    };
                    if !combo_active && newly_pressed && trigger_ok && mods_ok {
                        combo_active = true;
                        down_at = Some(Instant::now());
                        on_down();
                    }
                }
                EventType::KeyRelease(k) => {
                    pressed.remove(&k);
                    let mods_ok = target.matches_modifiers(
                        pressed.contains(&RdevKey::Alt),
                        pressed.contains(&RdevKey::AltGr),
                        pressed.contains(&RdevKey::ControlLeft),
                        pressed.contains(&RdevKey::ControlRight),
                        pressed.contains(&RdevKey::MetaLeft),
                        pressed.contains(&RdevKey::MetaRight),
                        pressed.contains(&RdevKey::ShiftLeft),
                        pressed.contains(&RdevKey::ShiftRight),
                        false,
                    );
                    let key_released = rdev_key_for_trigger(target.trigger_key())
                        .map(|tk| k == tk)
                        .unwrap_or(false);
                    if combo_active && (key_released || !mods_ok) {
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
