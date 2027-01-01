import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DictationPill } from "./DictationPill";

type Listener = (payload: unknown) => void;
const listeners = new Map<string, Listener>();
const unlistenFns: Array<ReturnType<typeof vi.fn>> = [];
const mockInvoke = vi.fn<(...args: unknown[]) => Promise<undefined>>(async () => undefined);

vi.mock("../lib/tauriBridge", () => ({
  listenEvent: vi.fn(async (event: string, handler: Listener) => {
    listeners.set(event, handler);
    const unlisten = vi.fn(() => {
      listeners.delete(event);
    });
    unlistenFns.push(unlisten);
    return unlisten;
  }),
  invokeCmd: (...args: unknown[]) => mockInvoke(...args),
}));

describe("DictationPill", () => {
  beforeEach(() => {
    listeners.clear();
    unlistenFns.length = 0;
    mockInvoke.mockClear();
  });

  it("negative: renders nothing while idle with no error", async () => {
    const { container } = render(<DictationPill />);
    expect(container.firstChild).toBeNull();
  });

  it("positive: renders listening state with partial transcript and waveform, then transcribing", async () => {
    render(<DictationPill />);
    await act(async () => {});

    act(() => {
      listeners.get("dictation:state")?.({
        state: "listening",
        partial: "Hello TinySpeech",
        error: null,
      });
      listeners.get("audio:level")?.({ rms: 0.5 });
    });

    expect(screen.getByTestId("pill-listening")).toBeInTheDocument();
    expect(screen.getByTestId("pill-partial")).toHaveTextContent("Hello TinySpeech");

    act(() => {
      listeners.get("dictation:state")?.({
        state: "transcribing",
        partial: "",
        error: null,
      });
    });

    expect(screen.getByTestId("pill-transcribing")).toBeInTheDocument();
  });

  it("negative: renders error message when transcription fails", async () => {
    render(<DictationPill />);
    await act(async () => {});

    act(() => {
      listeners.get("dictation:state")?.({
        state: "idle",
        partial: "",
        error: "Microphone unavailable",
      });
    });

    expect(screen.getByTestId("pill-error")).toHaveTextContent("Microphone unavailable");
  });

  it("positive: unregisters all Tauri listeners on unmount to prevent memory leaks", async () => {
    const { unmount } = render(<DictationPill />);
    await act(async () => {});
    expect(unlistenFns.length).toBe(2);

    unmount();
    expect(unlistenFns[0]).toHaveBeenCalledTimes(1);
    expect(unlistenFns[1]).toHaveBeenCalledTimes(1);
  });

  it("positive: stop button invokes stop_dictation and cancel button dismisses transcribing immediately", async () => {
    vi.useFakeTimers();
    try {
      render(<DictationPill />);
      await act(async () => {});

      act(() => {
        listeners.get("dictation:state")?.({
          state: "listening",
          partial: "Test stop",
          error: null,
        });
      });

      fireEvent.click(screen.getByTestId("pill-stop-btn"));
      expect(mockInvoke).toHaveBeenCalledWith("stop_dictation");

      act(() => {
        listeners.get("dictation:state")?.({
          state: "transcribing",
          partial: "",
          error: null,
        });
      });
      expect(screen.getByText("Transcribing...")).toBeInTheDocument();

      act(() => {
        vi.advanceTimersByTime(1600);
      });
      expect(screen.getByText("Finishing up...")).toBeInTheDocument();

      fireEvent.click(screen.getByTestId("pill-cancel-btn"));
      expect(mockInvoke).toHaveBeenCalledWith("cancel_dictation");
      expect(screen.queryByTestId("dictation-pill")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("positive and negative: renders clamped 1-100% progress bar without jumping backward", async () => {
    render(<DictationPill />);
    await act(async () => {});

    act(() => {
      listeners.get("dictation:state")?.({
        state: "transcribing",
        partial: "",
        error: null,
        progress: 0,
      });
    });
    expect(screen.getByTestId("pill-progress-label")).toHaveTextContent("Transcribing 1%");
    expect(screen.getByTestId("pill-progress-bar")).toHaveStyle({ width: "1%" });

    act(() => {
      listeners.get("dictation:state")?.({
        state: "transcribing",
        partial: "",
        error: null,
        progress: 64,
      });
    });
    expect(screen.getByTestId("pill-progress-label")).toHaveTextContent("Transcribing 64%");

    // Backward update must be ignored
    act(() => {
      listeners.get("dictation:state")?.({
        state: "transcribing",
        partial: "",
        error: null,
        progress: 20,
      });
    });
    expect(screen.getByTestId("pill-progress-label")).toHaveTextContent("Transcribing 64%");

    // Over-100 value clamps cleanly to 100%
    act(() => {
      listeners.get("dictation:state")?.({
        state: "transcribing",
        partial: "",
        error: null,
        progress: 150,
      });
    });
    expect(screen.getByTestId("pill-progress-label")).toHaveTextContent("Finishing 100%");
    expect(screen.getByTestId("pill-progress-bar")).toHaveStyle({ width: "100%" });
  });
});
