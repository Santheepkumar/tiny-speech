use std::sync::atomic::AtomicU64;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// (e.g., `RightCmd`, `RightOption`, `RightCtrl`, `Fn`).
    pub key_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TriggerKey {
    None = 0,
    Space = 1,
    A = 2,
    B = 3,
    C = 4,
    D = 5,
    E = 6,
    F = 7,
    G = 8,
    H = 9,
    I = 10,
    J = 11,
    K = 12,
    L = 13,
    M = 14,
    N = 15,
    O = 16,
    P = 17,
    Q = 18,
    R = 19,
    S = 20,
    T = 21,
    U = 22,
    V = 23,
    W = 24,
    X = 25,
    Y = 26,
    Z = 27,
    F1 = 28,
    F2 = 29,
    F3 = 30,
    F4 = 31,
    F5 = 32,
    F6 = 33,
    F7 = 34,
    F8 = 35,
    F9 = 36,
    F10 = 37,
    F11 = 38,
    F12 = 39,
}

impl TriggerKey {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "space" => Some(Self::Space),
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            "c" => Some(Self::C),
            "d" => Some(Self::D),
            "e" => Some(Self::E),
            "f" => Some(Self::F),
            "g" => Some(Self::G),
            "h" => Some(Self::H),
            "i" => Some(Self::I),
            "j" => Some(Self::J),
            "k" => Some(Self::K),
            "l" => Some(Self::L),
            "m" => Some(Self::M),
            "n" => Some(Self::N),
            "o" => Some(Self::O),
            "p" => Some(Self::P),
            "q" => Some(Self::Q),
            "r" => Some(Self::R),
            "s" => Some(Self::S),
            "t" => Some(Self::T),
            "u" => Some(Self::U),
            "v" => Some(Self::V),
            "w" => Some(Self::W),
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            "z" => Some(Self::Z),
            "f1" => Some(Self::F1),
            "f2" => Some(Self::F2),
            "f3" => Some(Self::F3),
            "f4" => Some(Self::F4),
            "f5" => Some(Self::F5),
            "f6" => Some(Self::F6),
            "f7" => Some(Self::F7),
            "f8" => Some(Self::F8),
            "f9" => Some(Self::F9),
            "f10" => Some(Self::F10),
            "f11" => Some(Self::F11),
            "f12" => Some(Self::F12),
            _ => None,
        }
    }

    pub fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::Space,
            2 => Self::A,
            3 => Self::B,
            4 => Self::C,
            5 => Self::D,
            6 => Self::E,
            7 => Self::F,
            8 => Self::G,
            9 => Self::H,
            10 => Self::I,
            11 => Self::J,
            12 => Self::K,
            13 => Self::L,
            14 => Self::M,
            15 => Self::N,
            16 => Self::O,
            17 => Self::P,
            18 => Self::Q,
            19 => Self::R,
            20 => Self::S,
            21 => Self::T,
            22 => Self::U,
            23 => Self::V,
            24 => Self::W,
            25 => Self::X,
            26 => Self::Y,
            27 => Self::Z,
            28 => Self::F1,
            29 => Self::F2,
            30 => Self::F3,
            31 => Self::F4,
            32 => Self::F5,
            33 => Self::F6,
            34 => Self::F7,
            35 => Self::F8,
            36 => Self::F9,
            37 => Self::F10,
            38 => Self::F11,
            39 => Self::F12,
            _ => Self::None,
        }
    }

    pub fn as_name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Space => Some("space"),
            Self::A => Some("a"),
            Self::B => Some("b"),
            Self::C => Some("c"),
            Self::D => Some("d"),
            Self::E => Some("e"),
            Self::F => Some("f"),
            Self::G => Some("g"),
            Self::H => Some("h"),
            Self::I => Some("i"),
            Self::J => Some("j"),
            Self::K => Some("k"),
            Self::L => Some("l"),
            Self::M => Some("m"),
            Self::N => Some("n"),
            Self::O => Some("o"),
            Self::P => Some("p"),
            Self::Q => Some("q"),
            Self::R => Some("r"),
            Self::S => Some("s"),
            Self::T => Some("t"),
            Self::U => Some("u"),
            Self::V => Some("v"),
            Self::W => Some("w"),
            Self::X => Some("x"),
            Self::Y => Some("y"),
            Self::Z => Some("z"),
            Self::F1 => Some("f1"),
            Self::F2 => Some("f2"),
            Self::F3 => Some("f3"),
            Self::F4 => Some("f4"),
            Self::F5 => Some("f5"),
            Self::F6 => Some("f6"),
            Self::F7 => Some("f7"),
            Self::F8 => Some("f8"),
            Self::F9 => Some("f9"),
            Self::F10 => Some("f10"),
            Self::F11 => Some("f11"),
            Self::F12 => Some("f12"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum ModReq {
    None = 0,
    Any = 1,
    Left = 2,
    Right = 3,
}

impl ModReq {
    fn from_opt(opt: Option<ModifierSide>) -> Self {
        match opt {
            None => Self::None,
            Some(ModifierSide::Any) => Self::Any,
            Some(ModifierSide::Left) => Self::Left,
            Some(ModifierSide::Right) => Self::Right,
        }
    }

    fn from_bits(bits: u64) -> Self {
        match bits & 0b11 {
            1 => Self::Any,
            2 => Self::Left,
            3 => Self::Right,
            _ => Self::None,
        }
    }

    pub fn matches(self, left_down: bool, right_down: bool) -> bool {
        match self {
            Self::None => true,
            Self::Any => left_down || right_down,
            Self::Left => left_down,
            Self::Right => right_down,
        }
    }
}

/// Lock-free, zero-allocation packed shortcut representation read by global OS hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutMask(u64);

impl ShortcutMask {
    pub const EMPTY: Self = Self(0);

    pub fn from_u64(raw: u64) -> Self {
        Self(raw)
    }

    pub fn to_u64(self) -> u64 {
        self.0
    }

    pub fn is_valid(self) -> bool {
        self.0 != 0
    }

    pub fn trigger_key(self) -> TriggerKey {
        TriggerKey::from_u8((self.0 & 0xFF) as u8)
    }

    pub fn alt(self) -> ModReq {
        ModReq::from_bits(self.0 >> 8)
    }

    pub fn ctrl(self) -> ModReq {
        ModReq::from_bits(self.0 >> 10)
    }

    pub fn meta(self) -> ModReq {
        ModReq::from_bits(self.0 >> 12)
    }

    pub fn shift(self) -> ModReq {
        ModReq::from_bits(self.0 >> 14)
    }

    pub fn fn_key(self) -> bool {
        ((self.0 >> 16) & 1) != 0
    }

    #[allow(clippy::too_many_arguments)]
    pub fn matches_modifiers(
        self,
        left_alt: bool,
        right_alt: bool,
        left_ctrl: bool,
        right_ctrl: bool,
        left_meta: bool,
        right_meta: bool,
        left_shift: bool,
        right_shift: bool,
        fn_down: bool,
    ) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.alt().matches(left_alt, right_alt)
            && self.ctrl().matches(left_ctrl, right_ctrl)
            && self.meta().matches(left_meta, right_meta)
            && self.shift().matches(left_shift, right_shift)
            && (!self.fn_key() || fn_down)
    }
}

impl ParsedShortcut {
    pub fn to_mask(&self) -> ShortcutMask {
        let key = self
            .key_name
            .as_deref()
            .and_then(TriggerKey::from_name)
            .unwrap_or(TriggerKey::None) as u64;
        let alt = (ModReq::from_opt(self.alt) as u64) << 8;
        let ctrl = (ModReq::from_opt(self.ctrl) as u64) << 10;
        let meta = (ModReq::from_opt(self.meta) as u64) << 12;
        let shift = (ModReq::from_opt(self.shift) as u64) << 14;
        let fn_bit = if self.fn_key { 1u64 << 16 } else { 0 };
        ShortcutMask(key | alt | ctrl | meta | shift | fn_bit)
    }
}

/// Parse and validate a shortcut string such as:
/// - Combos: "Option+Space", "Alt+Space", "RightOption+Space", "Ctrl+Shift+K"
/// - Standalone side-specific modifiers: "RightCmd", "RightOption", "RightCtrl", "Fn"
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
            "cmd" | "command" | "meta" | "super" | "win" => parsed.meta = Some(ModifierSide::Any),
            "leftcmd" | "leftcommand" | "leftmeta" | "lcmd" | "leftwin" | "lwin" | "leftsuper" => {
                parsed.meta = Some(ModifierSide::Left)
            }
            "rightcmd" | "rightcommand" | "rightmeta" | "rcmd" | "rightwin" | "rwin"
            | "rightsuper" => parsed.meta = Some(ModifierSide::Right),
            "shift" => parsed.shift = Some(ModifierSide::Any),
            "leftshift" | "lshift" => parsed.shift = Some(ModifierSide::Left),
            "rightshift" | "rshift" => parsed.shift = Some(ModifierSide::Right),
            "fn" | "globe" => parsed.fn_key = true,
            other => {
                if trigger_key.is_some() {
                    return Err("Shortcut can only have one non-modifier trigger key".to_string());
                }
                if TriggerKey::from_name(other).is_none() {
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

pub fn spawn_global_hotkey_listener(
    app: &tauri::AppHandle,
    shortcut_mask: Arc<AtomicU64>,
    on_down: impl Fn() + Send + Sync + 'static,
    on_up: impl Fn(bool) + Send + Sync + 'static,
) {
    crate::platform::spawn_global_hotkey_listener(app, shortcut_mask, on_down, on_up);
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
    fn positive_parses_windows_linux_aliases() {
        let alt_space = validate_shortcut("Alt+Space").unwrap();
        assert_eq!(alt_space.alt, Some(ModifierSide::Any));
        assert_eq!(alt_space.key_name.as_deref(), Some("space"));

        let rwin = validate_shortcut("RightWin").unwrap();
        assert_eq!(rwin.meta, Some(ModifierSide::Right));
        assert_eq!(rwin.key_name, None);

        let rctrl = validate_shortcut("RightCtrl").unwrap();
        assert_eq!(rctrl.ctrl, Some(ModifierSide::Right));
        assert_eq!(rctrl.key_name, None);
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

    #[test]
    fn positive_and_negative_shortcut_mask_matching() {
        let rcmd_mask = validate_shortcut("RightCmd").unwrap().to_mask();
        assert!(rcmd_mask.is_valid());
        assert_eq!(rcmd_mask.trigger_key(), TriggerKey::None);
        assert!(rcmd_mask.matches_modifiers(false, false, false, false, false, true, false, false, false));
        // Negative: LeftCmd must NOT satisfy RightCmd
        assert!(!rcmd_mask.matches_modifiers(false, false, false, false, true, false, false, false, false));

        let combo_mask = validate_shortcut("Ctrl+Shift+K").unwrap().to_mask();
        assert_eq!(combo_mask.trigger_key(), TriggerKey::K);
        assert!(combo_mask.matches_modifiers(false, false, true, false, false, false, false, true, false));
        // Negative: missing Shift
        assert!(!combo_mask.matches_modifiers(false, false, true, false, false, false, false, false, false));

        let fn_mask = validate_shortcut("Fn").unwrap().to_mask();
        assert!(fn_mask.fn_key());
        assert!(fn_mask.matches_modifiers(false, false, false, false, false, false, false, false, true));
        assert!(!fn_mask.matches_modifiers(false, false, false, false, false, false, false, false, false));

        // Negative: empty mask never matches
        assert!(!ShortcutMask::EMPTY.is_valid());
        assert!(!ShortcutMask::EMPTY.matches_modifiers(true, true, true, true, true, true, true, true, true));
    }
}
