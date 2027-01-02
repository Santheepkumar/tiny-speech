use crate::paste::FrontmostAppInfo;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "linux")]
mod linux;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayServer {
    MacOS,
    Windows,
    LinuxX11,
    LinuxWayland,
}

impl DisplayServer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MacOS => "macos",
            Self::Windows => "windows",
            Self::LinuxX11 => "linux-x11",
            Self::LinuxWayland => "linux-wayland",
        }
    }

    pub fn auto_paste_supported(self) -> bool {
        !matches!(self, Self::LinuxWayland)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteChordKind {
    CmdV,
    CtrlV,
    CtrlShiftV,
    Osascript,
}

/// Pure helper to classify OS + Linux display server from environment variables.
pub fn detect_display_server_from_env(
    os: &str,
    xdg_session_type: Option<&str>,
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
) -> DisplayServer {
    match os {
        "macos" => DisplayServer::MacOS,
        "windows" => DisplayServer::Windows,
        _ => {
            let session = xdg_session_type
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let has_wayland = wayland_display.is_some_and(|v| !v.trim().is_empty());
            let has_x11 = x11_display.is_some_and(|v| !v.trim().is_empty());

            if session == "wayland" || (has_wayland && session != "x11") {
                DisplayServer::LinuxWayland
            } else if session == "x11" || has_x11 {
                DisplayServer::LinuxX11
            } else {
                DisplayServer::LinuxX11
            }
        }
    }
}

pub fn current_display_server() -> DisplayServer {
    let os = std::env::consts::OS;
    let xdg = std::env::var("XDG_SESSION_TYPE").ok();
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let x11 = std::env::var("DISPLAY").ok();
    detect_display_server_from_env(os, xdg.as_deref(), wayland.as_deref(), x11.as_deref())
}

const LINUX_TERMINAL_CLASSES: &[&str] = &[
    "alacritty",
    "kitty",
    "wezterm",
    "org.wezfurlong.wezterm",
    "gnome-terminal",
    "gnome-terminal-server",
    "konsole",
    "xterm",
    "uxterm",
    "foot",
    "tilix",
    "terminator",
    "urxvt",
    "st-256color",
    "xfce4-terminal",
    "mate-terminal",
    "ghostty",
];

/// Returns `true` when `wm_class` belongs to a Linux terminal emulator where paste requires Ctrl+Shift+V.
pub fn is_linux_terminal_class(wm_class: &str) -> bool {
    let trimmed = wm_class.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    LINUX_TERMINAL_CLASSES
        .iter()
        .any(|term| lower == *term || lower.contains(term))
}

pub fn configure_overlay_window(pill: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    macos::configure_overlay_window(pill);
    #[cfg(target_os = "windows")]
    windows::configure_overlay_window(pill);
    #[cfg(target_os = "linux")]
    linux::configure_overlay_window(pill);
}

pub fn set_overlay_visible(app: &tauri::AppHandle, pill: &tauri::WebviewWindow, visible: bool) {
    #[cfg(target_os = "macos")]
    macos::set_overlay_visible(app, pill, visible);
    #[cfg(target_os = "windows")]
    windows::set_overlay_visible(app, pill, visible);
    #[cfg(target_os = "linux")]
    linux::set_overlay_visible(app, pill, visible);
}

pub fn frontmost_app_info(app: &tauri::AppHandle) -> Option<FrontmostAppInfo> {
    #[cfg(target_os = "macos")]
    {
        macos::frontmost_app_info(app)
    }
    #[cfg(target_os = "windows")]
    {
        windows::frontmost_app_info(app)
    }
    #[cfg(target_os = "linux")]
    {
        linux::frontmost_app_info(app)
    }
}

pub fn restore_focus_to_pid(app: &tauri::AppHandle, target_pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::restore_focus_to_pid(app, target_pid)
    }
    #[cfg(target_os = "windows")]
    {
        windows::restore_focus_to_pid(app, target_pid)
    }
    #[cfg(target_os = "linux")]
    {
        linux::restore_focus_to_pid(app, target_pid)
    }
}

pub fn check_input_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::check_input_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn request_input_permission(app: &tauri::AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::request_input_permission(app)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        true
    }
}

pub fn keyboard_is_plain_layout(app: &tauri::AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::keyboard_is_plain_layout(app)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        true
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        false
    }
}

pub fn type_unicode_into_pid(target_pid: i32, chunks: &[Vec<u16>]) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::type_unicode_into_pid(target_pid, chunks)
    }
    #[cfg(target_os = "windows")]
    {
        windows::type_unicode_into_pid(target_pid, chunks)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (target_pid, chunks);
        false
    }
}

pub fn wait_for_conflicting_modifiers() {
    #[cfg(target_os = "macos")]
    macos::wait_for_conflicting_modifiers();
    #[cfg(target_os = "windows")]
    windows::wait_for_conflicting_modifiers();
    #[cfg(target_os = "linux")]
    linux::wait_for_conflicting_modifiers();
}

pub fn write_clipboard_transient(app: &tauri::AppHandle, text: &str) -> Result<isize, String> {
    #[cfg(target_os = "macos")]
    {
        macos::write_clipboard_transient(app, text)
    }
    #[cfg(target_os = "windows")]
    {
        windows::write_clipboard_transient(app, text)
    }
    #[cfg(target_os = "linux")]
    {
        linux::write_clipboard_transient(app, text)
    }
}

pub fn clipboard_change_count(app: &tauri::AppHandle) -> isize {
    #[cfg(target_os = "macos")]
    {
        macos::clipboard_change_count(app)
    }
    #[cfg(target_os = "windows")]
    {
        windows::clipboard_change_count(app)
    }
    #[cfg(target_os = "linux")]
    {
        linux::clipboard_change_count(app)
    }
}

pub fn send_paste_chord(
    app: &tauri::AppHandle,
    target_bundle_or_class: &str,
) -> Result<PasteChordKind, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = target_bundle_or_class;
        macos::send_paste_chord(app)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = target_bundle_or_class;
        windows::send_paste_chord(app)
    }
    #[cfg(target_os = "linux")]
    {
        linux::send_paste_chord(app, target_bundle_or_class)
    }
}

pub fn spawn_global_hotkey_listener(
    app: &tauri::AppHandle,
    shortcut_mask: Arc<AtomicU64>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    #[cfg(target_os = "macos")]
    macos::spawn_global_hotkey_listener(app, shortcut_mask, on_down, on_up);
    #[cfg(target_os = "windows")]
    windows::spawn_global_hotkey_listener(app, shortcut_mask, on_down, on_up);
    #[cfg(target_os = "linux")]
    linux::spawn_global_hotkey_listener(app, shortcut_mask, on_down, on_up);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_and_negative_detect_display_server() {
        assert_eq!(
            detect_display_server_from_env("macos", None, None, None),
            DisplayServer::MacOS
        );
        assert_eq!(
            detect_display_server_from_env("windows", None, None, None),
            DisplayServer::Windows
        );
        assert_eq!(
            detect_display_server_from_env("linux", Some("wayland"), Some("wayland-0"), Some(":0")),
            DisplayServer::LinuxWayland
        );
        assert_eq!(
            detect_display_server_from_env("linux", Some("x11"), None, Some(":0")),
            DisplayServer::LinuxX11
        );
        // Wayland socket without XDG_SESSION_TYPE still detects Wayland
        assert_eq!(
            detect_display_server_from_env("linux", None, Some("wayland-1"), None),
            DisplayServer::LinuxWayland
        );
        // Unset env defaults to X11
        assert_eq!(
            detect_display_server_from_env("linux", None, None, None),
            DisplayServer::LinuxX11
        );

        assert!(DisplayServer::MacOS.auto_paste_supported());
        assert!(DisplayServer::Windows.auto_paste_supported());
        assert!(DisplayServer::LinuxX11.auto_paste_supported());
        assert!(!DisplayServer::LinuxWayland.auto_paste_supported());
    }

    #[test]
    fn positive_and_negative_linux_terminal_class() {
        assert!(is_linux_terminal_class("kitty"));
        assert!(is_linux_terminal_class("Alacritty"));
        assert!(is_linux_terminal_class("gnome-terminal-server"));
        assert!(is_linux_terminal_class("org.wezfurlong.wezterm"));
        assert!(is_linux_terminal_class("konsole"));

        assert!(!is_linux_terminal_class(""));
        assert!(!is_linux_terminal_class("firefox"));
        assert!(!is_linux_terminal_class("code"));
        assert!(!is_linux_terminal_class("google-chrome"));
    }
}
