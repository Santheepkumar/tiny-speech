import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Globe,
  History,
  Settings,
  Trash2,
} from "lucide-react";
import { invokeCmd, listenEvent } from "../lib/tauriBridge";
import {
  validateShortcutClient,
  shortcutFromKeyboardEvent,
  type AppSettings,
  type HistoryEntry,
  type RuntimeStatus,
  type TriggerMode,
} from "../types";

const MAC_SHORTCUT_PRESETS = ["Option+Space", "RightOption", "RightCmd", "F5"];
const DESKTOP_SHORTCUT_PRESETS = ["Alt+Space", "Ctrl+Space", "RightCtrl", "F5"];

type Tab = "general" | "languages" | "history";

const DEFAULT_SETTINGS: AppSettings = {
  shortcut: "Option+Space",
  mode: "both",
  mic_device: "default",
  language: "en",
  model_pack: "en-ru-uk",
  restore_clipboard: true,
  idle_unload_minutes: 10,
};

export function SettingsWindow() {
  const [tab, setTab] = useState<Tab>("general");
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [mics, setMics] = useState<string[]>([]);
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [status, setStatus] = useState<RuntimeStatus>({
    model_ready: false,
    model_error: null,
    accessibility_granted: true,
    supported_langs: ["en"],
  });
  const [search, setSearch] = useState("");
  const [shortcutError, setShortcutError] = useState<string | null>(null);
  const [recordingShortcut, setRecordingShortcut] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const loadAll = useCallback(async () => {
    try {
      const [s, m, h, st] = await Promise.all([
        invokeCmd<AppSettings>("get_settings"),
        invokeCmd<string[]>("list_mics"),
        invokeCmd<HistoryEntry[]>("get_history"),
        invokeCmd<RuntimeStatus>("get_runtime_status"),
      ]);
      setSettings(s);
      setMics(m);
      setHistory(h);
      setStatus(st);
    } catch {
      // Ignore during isolated test renders if bridge is unavailable
    }
  }, []);

  useEffect(() => {
    loadAll();
    let active = true;
    const unlisteners: Array<() => void> = [];

    listenEvent<void>("history:updated", () => {
      if (active) invokeCmd<HistoryEntry[]>("get_history").then(setHistory).catch(() => {});
    }).then((u) => {
      if (active) unlisteners.push(u);
      else u();
    });

    listenEvent<void>("runtime:status", () => {
      if (active) invokeCmd<RuntimeStatus>("get_runtime_status").then(setStatus).catch(() => {});
    }).then((u) => {
      if (active) unlisteners.push(u);
      else u();
    });

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [loadAll]);

  const currentPlatform = status.platform ?? "macos";
  const isMac = currentPlatform === "macos";
  const isWaylandNoPaste =
    currentPlatform === "linux-wayland" && status.auto_paste_supported === false;
  const shortcutPresets = isMac ? MAC_SHORTCUT_PRESETS : DESKTOP_SHORTCUT_PRESETS;

  useEffect(() => {
    if (!isMac || status.accessibility_granted) return;

    let timer: ReturnType<typeof setInterval> | null = null;
    const poll = () => {
      if (!document.hidden) {
        invokeCmd<RuntimeStatus>("get_runtime_status").then(setStatus).catch(() => {});
      }
    };
    const startPolling = () => {
      if (!timer && !document.hidden) {
        timer = setInterval(poll, 2000);
      }
    };
    const stopPolling = () => {
      if (timer) {
        clearInterval(timer);
        timer = null;
      }
    };
    const onVisibilityChange = () => {
      if (document.hidden) {
        stopPolling();
      } else {
        poll();
        startPolling();
      }
    };

    startPolling();
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      stopPolling();
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [isMac, status.accessibility_granted]);

  useEffect(() => {
    if (!recordingShortcut) return;
    let pendingModifier: string | null = null;

    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.code === "Escape") {
        setRecordingShortcut(false);
        return;
      }
      const mapped = shortcutFromKeyboardEvent(e, currentPlatform);
      if (!mapped) return;

      // If it's a standalone modifier (e.g. RightCmd), wait for keyup in case user is adding a second key
      if (
        [
          "RightCmd",
          "LeftCmd",
          "RightWin",
          "LeftWin",
          "RightOption",
          "LeftOption",
          "RightAlt",
          "LeftAlt",
          "RightCtrl",
          "LeftCtrl",
          "RightShift",
          "LeftShift",
        ].includes(mapped)
      ) {
        pendingModifier = mapped;
        return;
      }

      pendingModifier = null;
      setRecordingShortcut(false);
      handleSaveSettings({ ...settings, shortcut: mapped });
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (!pendingModifier) return;
      e.preventDefault();
      const chosen = pendingModifier;
      pendingModifier = null;
      setRecordingShortcut(false);
      handleSaveSettings({ ...settings, shortcut: chosen });
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
    };
  }, [recordingShortcut, settings, currentPlatform]);

  const handleSaveSettings = async (next: AppSettings) => {
    const err = validateShortcutClient(next.shortcut);
    setShortcutError(err);
    setSettings(next);
    if (err) return;

    try {
      const updated = await invokeCmd<AppSettings>("update_settings", { settings: next });
      setSettings(updated);
      setSavedNotice(true);
      setTimeout(() => setSavedNotice(false), 1500);
    } catch (e) {
      setShortcutError(String(e));
    }
  };

  const handleCopy = async (entry: HistoryEntry) => {
    try {
      await navigator.clipboard.writeText(entry.text);
      setCopiedId(entry.id);
      setTimeout(() => setCopiedId(null), 1500);
    } catch {
      // Clipboard write may be blocked in headless environments
    }
  };

  const handleClearHistory = async () => {
    await invokeCmd<void>("clear_history");
    setHistory([]);
  };

  const filteredHistory = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return history;
    return history.filter((item) => item.text.toLowerCase().includes(q));
  }, [history, search]);

  return (
    <div className="min-h-screen bg-zinc-950 text-zinc-100 flex flex-col">
      <header className="px-5 py-4 border-b border-zinc-800/80 flex items-center justify-between">
        <div className="flex items-center gap-2.5">
          <img
            src="/logo.png"
            alt="TinySpeech logo"
            className="w-8 h-8 rounded-lg object-cover shadow-sm"
          />
          <div>
            <h1 className="text-sm font-semibold tracking-tight">TinySpeech</h1>
            <p className="text-xs text-zinc-400">
              {status.model_ready
                ? status.model_loaded === false
                  ? "TinyASR Ready (Idle Sleep · Saves Battery)"
                  : "TinyASR Ready (100% Offline)"
                : status.model_error
                  ? `Model error: ${status.model_error}`
                  : "Loading TinyASR model..."}
            </p>
          </div>
        </div>
        {savedNotice && (
          <span data-testid="saved-badge" className="text-xs text-emerald-400 flex items-center gap-1">
            <Check className="w-3.5 h-3.5" /> Saved
          </span>
        )}
      </header>

      {isMac && !status.accessibility_granted && (
        <div
          data-testid="accessibility-warning"
          className="mx-5 mt-4 p-3 rounded-lg bg-amber-500/10 border border-amber-500/30 flex items-center justify-between gap-3 text-xs text-amber-200"
        >
          <div className="flex items-start gap-2.5">
            <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
            <span>
              Accessibility permission is required on macOS for global shortcuts and auto-paste.
            </span>
          </div>
          <button
            type="button"
            onClick={() => invokeCmd<boolean>("request_accessibility").catch(() => {})}
            className="px-2.5 py-1.5 rounded-md bg-amber-500/20 hover:bg-amber-500/30 text-amber-100 font-medium shrink-0 transition-colors"
          >
            Grant Access
          </button>
        </div>
      )}

      {isWaylandNoPaste && (
        <div
          data-testid="wayland-notice"
          className="mx-5 mt-4 p-3 rounded-lg bg-sky-500/10 border border-sky-500/30 flex items-start gap-2.5 text-xs text-sky-200"
        >
          <AlertTriangle className="w-4 h-4 text-sky-400 shrink-0 mt-0.5" />
          <span>
            Wayland session detected: transcriptions will be copied to your clipboard automatically
            when compositor input injection is restricted.
          </span>
        </div>
      )}

      <nav className="px-5 pt-3 flex gap-2 border-b border-zinc-800/80">
        {[
          { id: "general" as const, label: "General", icon: Settings },
          { id: "languages" as const, label: "Languages", icon: Globe },
          { id: "history" as const, label: "History", icon: History },
        ].map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            onClick={() => setTab(id)}
            className={`px-3 py-2 text-xs font-medium flex items-center gap-1.5 border-b-2 transition-colors ${
              tab === id
                ? "border-indigo-500 text-zinc-100"
                : "border-transparent text-zinc-400 hover:text-zinc-200"
            }`}
          >
            <Icon className="w-3.5 h-3.5" />
            {label}
          </button>
        ))}
      </nav>

      <main className="p-5 flex-1 overflow-y-auto space-y-5">
        {tab === "general" && (
          <div className="space-y-4">
            <div>
              <label htmlFor="shortcut-input" className="block text-xs font-medium text-zinc-300 mb-1.5">
                Global Dictation Shortcut
              </label>
              <div className="flex gap-2">
                <input
                  id="shortcut-input"
                  type="text"
                  value={settings.shortcut}
                  onChange={(e) => handleSaveSettings({ ...settings, shortcut: e.target.value })}
                  placeholder={
                    isMac
                      ? "Option+Space, RightCmd, RightOption, F5"
                      : "Alt+Space, Ctrl+Space, RightCtrl, F5"
                  }
                  className="flex-1 rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-indigo-500"
                />
                <button
                  type="button"
                  data-testid="record-shortcut-btn"
                  onClick={() => setRecordingShortcut((v) => !v)}
                  className={`px-3 py-2 rounded-lg text-xs font-medium border transition-colors shrink-0 ${
                    recordingShortcut
                      ? "bg-indigo-600 border-indigo-500 text-white animate-pulse"
                      : "bg-zinc-900 border-zinc-800 text-zinc-200 hover:border-zinc-700"
                  }`}
                >
                  {recordingShortcut ? "Press keys..." : "Record"}
                </button>
              </div>
              <div className="flex flex-wrap gap-1.5 mt-2">
                {shortcutPresets.map((preset) => (
                  <button
                    key={preset}
                    type="button"
                    onClick={() => handleSaveSettings({ ...settings, shortcut: preset })}
                    className={`px-2 py-0.5 rounded text-[11px] border transition-colors ${
                      settings.shortcut === preset
                        ? "bg-indigo-500/20 border-indigo-500/50 text-indigo-300"
                        : "bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {preset}
                  </button>
                ))}
              </div>
              {shortcutError && (
                <p data-testid="shortcut-error" className="mt-1.5 text-xs text-rose-400">
                  {shortcutError}
                </p>
              )}
            </div>

            <div>
              <label htmlFor="mode-select" className="block text-xs font-medium text-zinc-300 mb-1.5">
                Trigger Mode
              </label>
              <select
                id="mode-select"
                value={settings.mode}
                onChange={(e) =>
                  handleSaveSettings({ ...settings, mode: e.target.value as TriggerMode })
                }
                className="w-full rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-indigo-500"
              >
                <option value="both">Both (Hold for Push-to-Talk, Tap to Toggle)</option>
                <option value="push_to_talk">Push-to-Talk Only</option>
                <option value="toggle">Toggle Only</option>
              </select>
            </div>

            <div>
              <label htmlFor="mic-select" className="block text-xs font-medium text-zinc-300 mb-1.5">
                Microphone
              </label>
              <select
                id="mic-select"
                value={settings.mic_device}
                onChange={(e) => handleSaveSettings({ ...settings, mic_device: e.target.value })}
                className="w-full rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-indigo-500"
              >
                <option value="default">System Default Microphone</option>
                {mics.map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label htmlFor="idle-unload-select" className="block text-xs font-medium text-zinc-300 mb-1.5">
                Battery Saver (Idle Model Unload)
              </label>
              <select
                id="idle-unload-select"
                value={settings.idle_unload_minutes ?? 10}
                onChange={(e) =>
                  handleSaveSettings({
                    ...settings,
                    idle_unload_minutes: Number(e.target.value),
                  })
                }
                className="w-full rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-indigo-500"
              >
                <option value={0}>Keep Loaded (Instant Wake)</option>
                <option value={5}>Unload after 5 minutes idle</option>
                <option value={10}>Unload after 10 minutes idle (Recommended)</option>
                <option value={30}>Unload after 30 minutes idle</option>
              </select>
            </div>

            <label className="flex items-center justify-between pt-1 cursor-pointer">
              <span className="text-xs text-zinc-300">Restore previous clipboard after auto-paste</span>
              <input
                type="checkbox"
                checked={settings.restore_clipboard}
                onChange={(e) =>
                  handleSaveSettings({ ...settings, restore_clipboard: e.target.checked })
                }
                className="accent-indigo-500 w-4 h-4"
              />
            </label>
          </div>
        )}

        {tab === "languages" && (
          <div className="space-y-4">
            <div className="p-3.5 rounded-lg bg-zinc-900 border border-zinc-800 flex items-center justify-between">
              <div>
                <p className="text-sm font-medium">Bundled Model: en-ru-uk (INT4)</p>
                <p className="text-xs text-zinc-400">~32 MiB · English, Russian, Ukrainian · Offline</p>
              </div>
              <span className="text-xs px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-400">
                Installed
              </span>
            </div>

            <div>
              <label htmlFor="lang-select" className="block text-xs font-medium text-zinc-300 mb-1.5">
                Active Recognition Language
              </label>
              <select
                id="lang-select"
                value={settings.language}
                onChange={(e) => handleSaveSettings({ ...settings, language: e.target.value })}
                className="w-full rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-indigo-500"
              >
                {(status.supported_langs.length > 0 ? status.supported_langs : ["en", "ru", "uk"]).map(
                  (lang) => (
                    <option key={lang} value={lang}>
                      {lang}
                    </option>
                  )
                )}
              </select>
            </div>
          </div>
        )}

        {tab === "history" && (
          <div className="space-y-3">
            <div className="flex items-center gap-2">
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Search transcriptions..."
                className="flex-1 rounded-lg bg-zinc-900 border border-zinc-800 px-3 py-1.5 text-xs text-zinc-100 focus:outline-none focus:border-indigo-500"
              />
              <button
                type="button"
                onClick={handleClearHistory}
                disabled={history.length === 0}
                className="px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800 text-xs text-zinc-300 hover:text-rose-400 disabled:opacity-40 flex items-center gap-1"
              >
                <Trash2 className="w-3.5 h-3.5" /> Clear
              </button>
            </div>

            {filteredHistory.length === 0 ? (
              <p className="text-xs text-zinc-500 text-center py-8">No transcriptions yet.</p>
            ) : (
              <ul className="space-y-2">
                {filteredHistory.map((item) => (
                  <li
                    key={item.id}
                    className="p-3 rounded-lg bg-zinc-900 border border-zinc-800 flex items-start justify-between gap-3"
                  >
                    <div className="min-w-0 flex-1">
                      <p className="text-xs text-zinc-100 break-words">{item.text}</p>
                      <p className="text-[11px] text-zinc-500 mt-1">
                        {item.language} · {(item.duration_ms / 1000).toFixed(1)}s
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-label={`Copy ${item.id}`}
                      onClick={() => handleCopy(item)}
                      className="p-1.5 rounded hover:bg-zinc-800 text-zinc-400 hover:text-zinc-100 shrink-0"
                    >
                      {copiedId === item.id ? (
                        <Check className="w-3.5 h-3.5 text-emerald-400" />
                      ) : (
                        <Copy className="w-3.5 h-3.5" />
                      )}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </main>
    </div>
  );
}
