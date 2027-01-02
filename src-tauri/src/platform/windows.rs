use crate::hotkey::{ShortcutMask, TriggerKey};
use crate::paste::FrontmostAppInfo;
use crate::platform::PasteChordKind;
use arboard::Clipboard;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, CloseHandle, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VK_CONTROL, VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5,
    VK_F6, VK_F7, VK_F8, VK_F9, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowLongPtrW,
    GetWindowThreadProcessId, SetForegroundWindow, SetWindowLongPtrW, SetWindowsHookExW,
    ShowWindow, TranslateMessage, GWL_EXSTYLE, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SW_HIDE,
    SW_SHOWNOACTIVATE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

const CF_UNICODETEXT: u32 = 13;

pub fn configure_overlay_window(pill: &tauri::WebviewWindow) {
    if let Ok(hwnd) = pill.hwnd() {
        let raw_hwnd = hwnd.0 as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE);
            let next = ex | (WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW) as isize;
            SetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE, next);
        }
    }
}

pub fn set_overlay_visible(app: &tauri::AppHandle, pill: &tauri::WebviewWindow, visible: bool) {
    if let Ok(hwnd) = pill.hwnd() {
        let hwnd_addr = hwnd.0 as usize;
        let _ = app.run_on_main_thread(move || unsafe {
            let raw_hwnd = hwnd_addr as HWND;
            if visible {
                ShowWindow(raw_hwnd, SW_SHOWNOACTIVATE);
            } else {
                ShowWindow(raw_hwnd, SW_HIDE);
            }
        });
    } else if visible {
        let _ = pill.show();
    } else {
        let _ = pill.hide();
    }
}

pub fn frontmost_app_info(_app: &tauri::AppHandle) -> Option<FrontmostAppInfo> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let name = query_process_name(pid).unwrap_or_else(|| "WindowsApp".to_string());
        Some(FrontmostAppInfo {
            pid: pid as i32,
            bundle_id: name.to_ascii_lowercase(),
            name,
        })
    }
}

unsafe fn query_process_name(pid: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
    CloseHandle(handle);
    if ok == 0 || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let exe = std::path::Path::new(&full)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&full)
        .to_string();
    Some(exe)
}

pub fn restore_focus_to_pid(app: &tauri::AppHandle, target_pid: i32) -> bool {
    if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
        return true;
    }
    let Some(target_hwnd) = find_main_hwnd_for_pid(target_pid as u32) else {
        return false;
    };

    unsafe {
        let fg = GetForegroundWindow();
        let fg_tid = if fg.is_null() {
            0
        } else {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        };
        let cur_tid = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
        let _ = SetForegroundWindow(target_hwnd);
        if attached {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }
    }

    for _ in 0..15 {
        if frontmost_app_info(app).is_some_and(|a| a.pid == target_pid) {
            std::thread::sleep(std::time::Duration::from_millis(30));
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

fn find_main_hwnd_for_pid(target_pid: u32) -> Option<HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};

    struct SearchState {
        target_pid: u32,
        found: usize,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut SearchState);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == state.target_pid {
            state.found = hwnd as usize;
            return 0;
        }
        1
    }

    let mut state = SearchState {
        target_pid,
        found: 0,
    };
    unsafe {
        EnumWindows(Some(enum_proc), &mut state as *mut SearchState as LPARAM);
    }
    if state.found == 0 {
        None
    } else {
        Some(state.found as HWND)
    }
}

pub fn wait_for_conflicting_modifiers() {
    let deadline = Instant::now() + std::time::Duration::from_millis(450);
    unsafe {
        while Instant::now() < deadline {
            let alt = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            let lwin = (GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0;
            let rwin = (GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0;
            if !alt && !shift && !ctrl && !lwin && !rwin {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}

pub fn write_clipboard_transient(_app: &tauri::AppHandle, text: &str) -> Result<isize, String> {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            let mut cb = Clipboard::new()
                .map_err(|e| format!("Failed to open Windows clipboard: {e}"))?;
            cb.set_text(text.to_string())
                .map_err(|e| format!("Failed to set clipboard text: {e}"))?;
            return Ok(GetClipboardSequenceNumber() as isize);
        }

        if EmptyClipboard() == 0 {
            CloseClipboard();
            return Err("EmptyClipboard failed".to_string());
        }

        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            CloseClipboard();
            return Err("GlobalAlloc failed for clipboard text".to_string());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            CloseClipboard();
            return Err("GlobalLock failed for clipboard text".to_string());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        SetClipboardData(CF_UNICODETEXT, hmem);

        // Mark transient so Windows 10/11 Clipboard History skips storing dictated text
        set_clipboard_zero_dword("CanIncludeInClipboardHistory");
        set_clipboard_zero_dword("ExcludeClipboardContentFromMonitorProcessing");

        CloseClipboard();
        Ok(GetClipboardSequenceNumber() as isize)
    }
}

unsafe fn set_clipboard_zero_dword(name: &str) {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let fmt = RegisterClipboardFormatW(wide.as_ptr());
    if fmt == 0 {
        return;
    }
    let hmem = GlobalAlloc(GMEM_MOVEABLE, 4);
    if hmem.is_null() {
        return;
    }
    let ptr = GlobalLock(hmem) as *mut u32;
    if !ptr.is_null() {
        *ptr = 0;
        GlobalUnlock(hmem);
        SetClipboardData(fmt, hmem);
    }
}

pub fn clipboard_change_count(_app: &tauri::AppHandle) -> isize {
    unsafe { GetClipboardSequenceNumber() as isize }
}

pub fn send_paste_chord(_app: &tauri::AppHandle) -> Result<PasteChordKind, String> {
    let inputs = [
        vk_input(VK_CONTROL, false),
        vk_input(b'V' as u16, false),
        vk_input(b'V' as u16, true),
        vk_input(VK_CONTROL, true),
    ];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent != inputs.len() as u32 {
        return Err(format!("SendInput sent {sent}/{} events", inputs.len()));
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    Ok(PasteChordKind::CtrlV)
}

pub fn type_unicode_into_pid(_pid: i32, chunks: &[Vec<u16>]) -> bool {
    let mut batch: Vec<INPUT> = Vec::new();
    for chunk in chunks {
        for &code_unit in chunk {
            batch.push(unicode_input(code_unit, false));
            batch.push(unicode_input(code_unit, true));
        }
    }
    if batch.is_empty() {
        return true;
    }
    let sent = unsafe {
        SendInput(
            batch.len() as u32,
            batch.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    sent == batch.len() as u32
}

fn vk_input(vk: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_input(code_unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: code_unit,
                dwFlags: KEYEVENTF_UNICODE | if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn vk_for_trigger(key: TriggerKey) -> Option<u16> {
    match key {
        TriggerKey::None => None,
        TriggerKey::Space => Some(VK_SPACE),
        TriggerKey::A => Some(b'A' as u16),
        TriggerKey::B => Some(b'B' as u16),
        TriggerKey::C => Some(b'C' as u16),
        TriggerKey::D => Some(b'D' as u16),
        TriggerKey::E => Some(b'E' as u16),
        TriggerKey::F => Some(b'F' as u16),
        TriggerKey::G => Some(b'G' as u16),
        TriggerKey::H => Some(b'H' as u16),
        TriggerKey::I => Some(b'I' as u16),
        TriggerKey::J => Some(b'J' as u16),
        TriggerKey::K => Some(b'K' as u16),
        TriggerKey::L => Some(b'L' as u16),
        TriggerKey::M => Some(b'M' as u16),
        TriggerKey::N => Some(b'N' as u16),
        TriggerKey::O => Some(b'O' as u16),
        TriggerKey::P => Some(b'P' as u16),
        TriggerKey::Q => Some(b'Q' as u16),
        TriggerKey::R => Some(b'R' as u16),
        TriggerKey::S => Some(b'S' as u16),
        TriggerKey::T => Some(b'T' as u16),
        TriggerKey::U => Some(b'U' as u16),
        TriggerKey::V => Some(b'V' as u16),
        TriggerKey::W => Some(b'W' as u16),
        TriggerKey::X => Some(b'X' as u16),
        TriggerKey::Y => Some(b'Y' as u16),
        TriggerKey::Z => Some(b'Z' as u16),
        TriggerKey::F1 => Some(VK_F1),
        TriggerKey::F2 => Some(VK_F2),
        TriggerKey::F3 => Some(VK_F3),
        TriggerKey::F4 => Some(VK_F4),
        TriggerKey::F5 => Some(VK_F5),
        TriggerKey::F6 => Some(VK_F6),
        TriggerKey::F7 => Some(VK_F7),
        TriggerKey::F8 => Some(VK_F8),
        TriggerKey::F9 => Some(VK_F9),
        TriggerKey::F10 => Some(VK_F10),
        TriggerKey::F11 => Some(VK_F11),
        TriggerKey::F12 => Some(VK_F12),
    }
}

struct WinHookState {
    shortcut_mask: Arc<AtomicU64>,
    on_down: Arc<dyn Fn() + Send + Sync>,
    on_up: Arc<dyn Fn(bool) + Send + Sync>,
    combo_active: bool,
    down_at: Option<Instant>,
    left_alt: bool,
    right_alt: bool,
    left_ctrl: bool,
    right_ctrl: bool,
    left_meta: bool,
    right_meta: bool,
    left_shift: bool,
    right_shift: bool,
}

static WIN_HOOK_STATE: OnceLock<Mutex<WinHookState>> = OnceLock::new();

pub fn spawn_global_hotkey_listener(
    _app: &tauri::AppHandle,
    shortcut_mask: Arc<AtomicU64>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    let _ = WIN_HOOK_STATE.set(Mutex::new(WinHookState {
        shortcut_mask,
        on_down: Arc::new(on_down),
        on_up: Arc::new(on_up),
        combo_active: false,
        down_at: None,
        left_alt: false,
        right_alt: false,
        left_ctrl: false,
        right_ctrl: false,
        left_meta: false,
        right_meta: false,
        left_shift: false,
        right_shift: false,
    }));

    unsafe extern "system" fn ll_keyboard_proc(
        n_code: i32,
        w_param: WPARAM,
        l_param: LPARAM,
    ) -> LRESULT {
        if n_code < 0 {
            return CallNextHookEx(std::ptr::null_mut(), n_code, w_param, l_param);
        }
        let kb = &*(l_param as *const KBDLLHOOKSTRUCT);
        if (kb.flags & LLKHF_INJECTED) != 0 {
            return CallNextHookEx(std::ptr::null_mut(), n_code, w_param, l_param);
        }

        let is_down = w_param == WM_KEYDOWN as WPARAM || w_param == WM_SYSKEYDOWN as WPARAM;
        let is_up = w_param == WM_KEYUP as WPARAM || w_param == WM_SYSKEYUP as WPARAM;
        let vk = kb.vkCode as u16;

        let mut suppress = false;
        let mut fire_down: Option<Arc<dyn Fn() + Send + Sync>> = None;
        let mut fire_up: Option<(Arc<dyn Fn(bool) + Send + Sync>, bool)> = None;

        if let Some(lock) = WIN_HOOK_STATE.get() {
            if let Ok(mut st) = lock.lock() {
                match vk {
                    v if v == VK_LMENU => st.left_alt = is_down,
                    v if v == VK_RMENU => st.right_alt = is_down,
                    v if v == VK_LCONTROL => st.left_ctrl = is_down,
                    v if v == VK_RCONTROL => st.right_ctrl = is_down,
                    v if v == VK_LWIN => st.left_meta = is_down,
                    v if v == VK_RWIN => st.right_meta = is_down,
                    v if v == VK_LSHIFT => st.left_shift = is_down,
                    v if v == VK_RSHIFT => st.right_shift = is_down,
                    _ => {}
                }

                let target = ShortcutMask::from_u64(st.shortcut_mask.load(Ordering::Relaxed));
                if target.is_valid() {
                    let mods_ok = target.matches_modifiers(
                        st.left_alt,
                        st.right_alt,
                        st.left_ctrl,
                        st.right_ctrl,
                        st.left_meta,
                        st.right_meta,
                        st.left_shift,
                        st.right_shift,
                        false,
                    );
                    let trigger = target.trigger_key();
                    if trigger == TriggerKey::None {
                        if is_down && !st.combo_active && mods_ok {
                            st.combo_active = true;
                            st.down_at = Some(Instant::now());
                            fire_down = Some(Arc::clone(&st.on_down));
                            suppress = true;
                        } else if is_up && st.combo_active && !mods_ok {
                            st.combo_active = false;
                            let held = st.down_at.map(|t| t.elapsed().as_millis() >= 280).unwrap_or(false);
                            st.down_at = None;
                            fire_up = Some((Arc::clone(&st.on_up), held));
                            suppress = true;
                        }
                    } else if let Some(target_vk) = vk_for_trigger(trigger) {
                        if is_down && vk == target_vk && mods_ok {
                            if !st.combo_active {
                                st.combo_active = true;
                                st.down_at = Some(Instant::now());
                                fire_down = Some(Arc::clone(&st.on_down));
                            }
                            suppress = true;
                        } else if is_up && st.combo_active && (vk == target_vk || !mods_ok) {
                            st.combo_active = false;
                            let held = st.down_at.map(|t| t.elapsed().as_millis() >= 280).unwrap_or(false);
                            st.down_at = None;
                            fire_up = Some((Arc::clone(&st.on_up), held));
                            if vk == target_vk {
                                suppress = true;
                            }
                        }
                    }
                }
            }
        }

        if let Some(cb) = fire_down {
            std::thread::spawn(move || cb());
        }
        if let Some((cb, held)) = fire_up {
            std::thread::spawn(move || cb(held));
        }

        if suppress {
            return 1;
        }
        CallNextHookEx(std::ptr::null_mut(), n_code, w_param, l_param)
    }

    std::thread::spawn(move || unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), std::ptr::null_mut(), 0);
        if hook.is_null() {
            eprintln!("Failed to install Windows WH_KEYBOARD_LL hook");
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}
