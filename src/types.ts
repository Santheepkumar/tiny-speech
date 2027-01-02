export type TriggerMode = "push_to_talk" | "toggle" | "both";
export type DictationState = "idle" | "listening" | "transcribing";

export interface AppSettings {
  shortcut: string;
  mode: TriggerMode;
  mic_device: string;
  language: string;
  model_pack: string;
  restore_clipboard: boolean;
  idle_unload_minutes?: number;
}

export interface HistoryEntry {
  id: string;
  text: string;
  language: string;
  timestamp_ms: number;
  duration_ms: number;
}

export interface RuntimeStatus {
  model_ready: boolean;
  model_error: string | null;
  accessibility_granted: boolean;
  supported_langs: string[];
  platform?: string;
  auto_paste_supported?: boolean;
  model_loaded?: boolean;
}

export interface PillStatePayload {
  state: DictationState;
  partial: string;
  error: string | null;
  progress?: number | null;
}

export interface AudioLevelPayload {
  rms: number;
}

const SIDE_MODIFIERS = new Set([
  "leftoption",
  "leftalt",
  "lalt",
  "loption",
  "rightoption",
  "rightalt",
  "ralt",
  "roption",
  "leftctrl",
  "leftcontrol",
  "lctrl",
  "rightctrl",
  "rightcontrol",
  "rctrl",
  "leftcmd",
  "leftcommand",
  "leftmeta",
  "lcmd",
  "leftwin",
  "lwin",
  "leftsuper",
  "rightcmd",
  "rightcommand",
  "rightmeta",
  "rcmd",
  "rightwin",
  "rwin",
  "rightsuper",
  "leftshift",
  "lshift",
  "rightshift",
  "rshift",
  "fn",
  "globe",
]);

const GENERIC_MODIFIERS = new Set([
  "option",
  "alt",
  "ctrl",
  "control",
  "cmd",
  "command",
  "meta",
  "super",
  "shift",
]);

export function validateShortcutClient(shortcut: string): string | null {
  const trimmed = shortcut.trim();
  if (!trimmed) return "Shortcut cannot be empty.";
  const parts = trimmed
    .split("+")
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);
  if (parts.length === 0) return "Shortcut cannot be empty.";

  const mods = parts.filter((p) => SIDE_MODIFIERS.has(p) || GENERIC_MODIFIERS.has(p));
  const keys = parts.filter((p) => !SIDE_MODIFIERS.has(p) && !GENERIC_MODIFIERS.has(p));

  if (keys.length === 0) {
    const hasSideSpecific = parts.some((p) => SIDE_MODIFIERS.has(p));
    if (!hasSideSpecific) {
      return "Specify Left or Right modifier (e.g., RightCmd, RightOption) or add a key.";
    }
    return null;
  }

  if (keys.length > 1) {
    return "Shortcut can only have one trigger key.";
  }

  const key = keys[0];
  const isFnKey = /^f([1-9]|1[0-2])$/.test(key);
  if (mods.length === 0 && !isFnKey) {
    return "Include a modifier (e.g. Option+Space) or use RightCmd / RightOption / F5.";
  }

  const normalized = parts.join("+");
  if (
    normalized === "cmd+v" ||
    normalized === "command+v" ||
    normalized === "ctrl+v" ||
    normalized === "control+v"
  ) {
    return "Cmd+V / Ctrl+V conflicts with auto-paste.";
  }
  return null;
}

/** Convert a browser KeyboardEvent into a normalized TinySpeech shortcut string. */
export function shortcutFromKeyboardEvent(
  e: {
    code: string;
    key: string;
    altKey: boolean;
    ctrlKey: boolean;
    metaKey: boolean;
    shiftKey: boolean;
  },
  platform = "macos"
): string | null {
  const isMac = platform === "macos";
  // Standalone side-specific modifier press (e.g., MetaRight -> RightCmd/RightWin, AltRight -> RightOption/RightAlt)
  switch (e.code) {
    case "MetaRight":
      return isMac ? "RightCmd" : "RightWin";
    case "MetaLeft":
      return isMac ? "LeftCmd" : "LeftWin";
    case "AltRight":
      return isMac ? "RightOption" : "RightAlt";
    case "AltLeft":
      return isMac ? "LeftOption" : "LeftAlt";
    case "ControlRight":
      return "RightCtrl";
    case "ControlLeft":
      return "LeftCtrl";
    case "ShiftRight":
      return "RightShift";
    case "ShiftLeft":
      return "LeftShift";
  }

  const parts: string[] = [];
  if (e.metaKey) parts.push(isMac ? "Cmd" : "Win");
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push(isMac ? "Option" : "Alt");
  if (e.shiftKey) parts.push("Shift");

  let keyLabel = "";
  if (e.code === "Space") {
    keyLabel = "Space";
  } else if (/^F([1-9]|1[0-2])$/.test(e.code)) {
    keyLabel = e.code;
  } else if (/^Key[A-Z]$/.test(e.code)) {
    keyLabel = e.code.slice(3);
  } else if (/^[a-zA-Z]$/.test(e.key)) {
    keyLabel = e.key.toUpperCase();
  } else {
    return null;
  }

  parts.push(keyLabel);
  return parts.join("+");
}
