import { useEffect, useState } from "react";
import { Loader2, Mic, Square, X } from "lucide-react";
import { invokeCmd, listenEvent } from "../lib/tauriBridge";
import type { AudioLevelPayload, DictationState, PillStatePayload } from "../types";

const BAR_WEIGHTS = [0.45, 0.75, 1.0, 0.85, 0.95, 0.65, 0.4];

export function DictationPill() {
  const [state, setState] = useState<DictationState>("idle");
  const [partial, setPartial] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [rms, setRms] = useState(0);
  const [progress, setProgress] = useState<number | null>(null);
  const [slowTranscribe, setSlowTranscribe] = useState(false);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    listenEvent<PillStatePayload>("dictation:state", (payload) => {
      if (!active) return;
      setState(payload.state);
      setPartial(payload.partial);
      setError(payload.error);
      if (payload.state === "idle" || payload.state === "listening") {
        setProgress(null);
      } else if (typeof payload.progress === "number" && Number.isFinite(payload.progress)) {
        const clamped = Math.max(1, Math.min(100, Math.round(payload.progress)));
        setProgress((prev) => (prev === null ? clamped : Math.max(prev, clamped)));
      }
      if (payload.state === "idle") {
        setRms(0);
      }
    }).then((unlisten) => {
      if (active) unlisteners.push(unlisten);
      else unlisten();
    });

    listenEvent<AudioLevelPayload>("audio:level", (payload) => {
      if (!active) return;
      setRms(Math.min(1, Math.max(0, payload.rms * 4.5)));
    }).then((unlisten) => {
      if (active) unlisteners.push(unlisten);
      else unlisten();
    });

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (state !== "transcribing") {
      setSlowTranscribe(false);
      return;
    }
    const timer = setTimeout(() => setSlowTranscribe(true), 1500);
    return () => clearTimeout(timer);
  }, [state]);

  if (state === "idle" && !error) {
    return null;
  }

  const label =
    progress !== null
      ? `${slowTranscribe || progress >= 90 ? "Finishing" : "Transcribing"} ${progress}%`
      : slowTranscribe
        ? "Finishing up..."
        : "Transcribing...";

  return (
    <div
      data-testid="dictation-pill"
      className="relative overflow-hidden h-[52px] w-[272px] mx-auto mt-1 rounded-full bg-zinc-950/92 border border-zinc-700/70 shadow-2xl px-3.5 flex items-center gap-3 text-zinc-100 backdrop-blur-md"
    >
      {error ? (
        <span data-testid="pill-error" className="text-xs text-rose-400 truncate w-full text-center">
          {error}
        </span>
      ) : state === "transcribing" ? (
        <div data-testid="pill-transcribing" className="flex items-center gap-2.5 w-full min-w-0">
          <Loader2 className="w-4 h-4 text-indigo-400 animate-spin shrink-0" />
          <span data-testid="pill-progress-label" className="text-xs font-medium text-zinc-200 flex-1 truncate tabular-nums">
            {label}
          </span>
          <button
            type="button"
            aria-label="Cancel transcription"
            data-testid="pill-cancel-btn"
            onClick={() => {
              setState("idle");
              setProgress(null);
              invokeCmd<void>("cancel_dictation").catch(() => {});
            }}
            className="w-5 h-5 rounded-full bg-zinc-800 hover:bg-rose-500/20 text-zinc-400 hover:text-rose-400 flex items-center justify-center shrink-0 transition-colors"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      ) : (
        <div data-testid="pill-listening" className="flex items-center gap-2.5 w-full min-w-0">
          <div className="w-6 h-6 rounded-full bg-indigo-500/20 flex items-center justify-center shrink-0">
            <Mic className="w-3.5 h-3.5 text-indigo-400" />
          </div>
          <div className="flex items-center gap-0.5 h-5 shrink-0" aria-label="Audio waveform">
            {BAR_WEIGHTS.map((weight, idx) => {
              const heightPct = Math.max(22, Math.min(100, Math.round(22 + rms * 78 * weight)));
              return (
                <span
                  key={idx}
                  className="w-1 rounded-full bg-indigo-400 transition-all duration-75"
                  style={{ height: `${heightPct}%` }}
                />
              );
            })}
          </div>
          <span data-testid="pill-partial" className="text-xs text-zinc-300 truncate flex-1">
            {partial || "Listening..."}
          </span>
          <button
            type="button"
            aria-label="Stop dictation"
            data-testid="pill-stop-btn"
            onClick={() => invokeCmd<void>("stop_dictation").catch(() => {})}
            className="w-5 h-5 rounded-full bg-zinc-800 hover:bg-rose-500/20 text-zinc-400 hover:text-rose-400 flex items-center justify-center shrink-0 transition-colors"
          >
            <Square className="w-2.5 h-2.5 fill-current" />
          </button>
        </div>
      )}
      {state === "transcribing" && !error && (
        <div className="absolute bottom-0 left-0 right-0 h-[2px] bg-zinc-800/70">
          <div
            data-testid="pill-progress-bar"
            className="h-full bg-indigo-400 transition-all duration-150"
            style={{ width: `${progress ?? 8}%` }}
          />
        </div>
      )}
    </div>
  );
}
