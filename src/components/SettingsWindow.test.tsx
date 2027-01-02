import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsWindow } from "./SettingsWindow";
import { shortcutFromKeyboardEvent, validateShortcutClient } from "../types";

const mockInvoke = vi.fn();

vi.mock("../lib/tauriBridge", () => ({
  invokeCmd: (...args: unknown[]) => mockInvoke(...args),
  listenEvent: vi.fn(async () => () => {}),
}));

describe("SettingsWindow", () => {
  beforeEach(() => {
    mockInvoke.mockReset();
  });

  it("positive: loads settings, updates mode, and searches/clears history", async () => {
    mockInvoke.mockImplementation(async (cmd: string, args?: { settings?: unknown }) => {
      if (cmd === "get_settings") {
        return {
          shortcut: "Option+Space",
          mode: "both",
          mic_device: "default",
          language: "en",
          model_pack: "en-ru-uk",
          restore_clipboard: true,
        };
      }
      if (cmd === "list_mics") return ["Built-in Mic"];
      if (cmd === "get_history") {
        return [
          { id: "1", text: "Schedule meeting tomorrow", language: "en", timestamp_ms: 1000, duration_ms: 900 },
          { id: "2", text: "Buy groceries", language: "en", timestamp_ms: 2000, duration_ms: 700 },
        ];
      }
      if (cmd === "get_runtime_status") {
        return {
          model_ready: true,
          model_error: null,
          accessibility_granted: true,
          supported_langs: ["en", "ru", "uk"],
        };
      }
      if (cmd === "update_settings") return args?.settings;
      if (cmd === "clear_history") return undefined;
      return null;
    });

    render(<SettingsWindow />);

    await waitFor(() => {
      expect(screen.getByText("TinyASR Ready (100% Offline)")).toBeInTheDocument();
    });
    expect(screen.queryByTestId("accessibility-warning")).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Trigger Mode"), { target: { value: "push_to_talk" } });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "update_settings",
        expect.objectContaining({
          settings: expect.objectContaining({ mode: "push_to_talk" }),
        })
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "History" }));
    expect(screen.getByText("Schedule meeting tomorrow")).toBeInTheDocument();

    fireEvent.change(screen.getByPlaceholderText("Search transcriptions..."), {
      target: { value: "groceries" },
    });
    expect(screen.queryByText("Schedule meeting tomorrow")).not.toBeInTheDocument();
    expect(screen.getByText("Buy groceries")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Clear" }));
    await waitFor(() => {
      expect(screen.getByText("No transcriptions yet.")).toBeInTheDocument();
    });
  });

  it("negative: shows accessibility warning when denied and rejects Cmd+V shortcut", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "get_settings") {
        return {
          shortcut: "Option+Space",
          mode: "both",
          mic_device: "default",
          language: "en",
          model_pack: "en-ru-uk",
          restore_clipboard: true,
        };
      }
      if (cmd === "list_mics") return [];
      if (cmd === "get_history") return [];
      if (cmd === "get_runtime_status") {
        return {
          model_ready: true,
          model_error: null,
          accessibility_granted: false,
          supported_langs: ["en"],
        };
      }
      return null;
    });

    render(<SettingsWindow />);

    await waitFor(() => {
      expect(screen.getByTestId("accessibility-warning")).toBeInTheDocument();
    });

    fireEvent.change(screen.getByLabelText("Global Dictation Shortcut"), {
      target: { value: "Cmd+V" },
    });

    expect(screen.getByTestId("shortcut-error")).toHaveTextContent("conflicts with auto-paste");
    expect(mockInvoke).not.toHaveBeenCalledWith("update_settings", expect.anything());

    fireEvent.change(screen.getByLabelText("Global Dictation Shortcut"), {
      target: { value: "Option" },
    });
    expect(screen.getByTestId("shortcut-error")).toHaveTextContent("Left or Right modifier");
  });

  it("positive: supports RightCmd preset and interactive Record Shortcut for RightOption", async () => {
    mockInvoke.mockImplementation(async (cmd: string, args?: { settings?: unknown }) => {
      if (cmd === "get_settings") {
        return {
          shortcut: "Option+Space",
          mode: "both",
          mic_device: "default",
          language: "en",
          model_pack: "en-ru-uk",
          restore_clipboard: true,
        };
      }
      if (cmd === "list_mics") return [];
      if (cmd === "get_history") return [];
      if (cmd === "get_runtime_status") {
        return {
          model_ready: true,
          model_error: null,
          accessibility_granted: true,
          supported_langs: ["en"],
        };
      }
      if (cmd === "update_settings") return args?.settings;
      return null;
    });

    render(<SettingsWindow />);
    await waitFor(() => {
      expect(screen.getByText("TinyASR Ready (100% Offline)")).toBeInTheDocument();
    });

    // Click RightCmd preset
    fireEvent.click(screen.getByRole("button", { name: "RightCmd" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "update_settings",
        expect.objectContaining({
          settings: expect.objectContaining({ shortcut: "RightCmd" }),
        })
      );
    });

    // Record standalone RightOption via keyboard events
    fireEvent.click(screen.getByTestId("record-shortcut-btn"));
    fireEvent.keyDown(window, { code: "AltRight", key: "Alt", altKey: true });
    fireEvent.keyUp(window, { code: "AltRight", key: "Alt", altKey: false });

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "update_settings",
        expect.objectContaining({
          settings: expect.objectContaining({ shortcut: "RightOption" }),
        })
      );
    });
  });

  it("positive: renders Windows/Linux presets, records RightWin/RightAlt, and updates idle model unload", async () => {
    mockInvoke.mockImplementation(async (cmd: string, args?: { settings?: unknown }) => {
      if (cmd === "get_settings") {
        return {
          shortcut: "Alt+Space",
          mode: "both",
          mic_device: "default",
          language: "en",
          model_pack: "en-ru-uk",
          restore_clipboard: true,
          idle_unload_minutes: 10,
        };
      }
      if (cmd === "list_mics") return [];
      if (cmd === "get_history") return [];
      if (cmd === "get_runtime_status") {
        return {
          model_ready: true,
          model_error: null,
          accessibility_granted: true,
          supported_langs: ["en"],
          platform: "windows",
          auto_paste_supported: true,
          model_loaded: true,
        };
      }
      if (cmd === "update_settings") return args?.settings;
      return null;
    });

    render(<SettingsWindow />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "RightCtrl" })).toBeInTheDocument();
    });
    expect(screen.queryByRole("button", { name: "RightCmd" })).not.toBeInTheDocument();
    expect(screen.queryByTestId("wayland-notice")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "RightCtrl" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "update_settings",
        expect.objectContaining({
          settings: expect.objectContaining({ shortcut: "RightCtrl" }),
        })
      );
    });

    fireEvent.change(screen.getByLabelText("Battery Saver (Idle Model Unload)"), {
      target: { value: "5" },
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "update_settings",
        expect.objectContaining({
          settings: expect.objectContaining({ idle_unload_minutes: 5 }),
        })
      );
    });

    // Record Windows RightAlt
    fireEvent.click(screen.getByTestId("record-shortcut-btn"));
    fireEvent.keyDown(window, { code: "AltRight", key: "Alt", altKey: true });
    fireEvent.keyUp(window, { code: "AltRight", key: "Alt", altKey: false });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "update_settings",
        expect.objectContaining({
          settings: expect.objectContaining({ shortcut: "RightAlt" }),
        })
      );
    });
  });

  it("positive: shows Wayland notice and idle-sleep model status when linux-wayland degrades paste", async () => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "get_settings") {
        return {
          shortcut: "Alt+Space",
          mode: "both",
          mic_device: "default",
          language: "en",
          model_pack: "en-ru-uk",
          restore_clipboard: true,
          idle_unload_minutes: 10,
        };
      }
      if (cmd === "list_mics") return [];
      if (cmd === "get_history") return [];
      if (cmd === "get_runtime_status") {
        return {
          model_ready: true,
          model_error: null,
          accessibility_granted: true,
          supported_langs: ["en"],
          platform: "linux-wayland",
          auto_paste_supported: false,
          model_loaded: false,
        };
      }
      return null;
    });

    render(<SettingsWindow />);
    await waitFor(() => {
      expect(screen.getByTestId("wayland-notice")).toBeInTheDocument();
    });
    expect(screen.getByText("TinyASR Ready (Idle Sleep · Saves Battery)")).toBeInTheDocument();
    expect(screen.queryByTestId("accessibility-warning")).not.toBeInTheDocument();
  });

  it("negative: pauses macOS accessibility polling while document is hidden", async () => {
    vi.useFakeTimers();
    const originalHidden = Object.getOwnPropertyDescriptor(document, "hidden");
    try {
      let hiddenVal = true;
      Object.defineProperty(document, "hidden", {
        configurable: true,
        get: () => hiddenVal,
      });

      mockInvoke.mockImplementation(async (cmd: string) => {
        if (cmd === "get_settings") {
          return {
            shortcut: "Option+Space",
            mode: "both",
            mic_device: "default",
            language: "en",
            model_pack: "en-ru-uk",
            restore_clipboard: true,
          };
        }
        if (cmd === "list_mics") return [];
        if (cmd === "get_history") return [];
        if (cmd === "get_runtime_status") {
          return {
            model_ready: true,
            model_error: null,
            accessibility_granted: false,
            supported_langs: ["en"],
            platform: "macos",
          };
        }
        return null;
      });

      render(<SettingsWindow />);
      await act(async () => {
        await Promise.resolve();
      });

      const initialCalls = mockInvoke.mock.calls.filter(([c]) => c === "get_runtime_status").length;
      await act(async () => {
        vi.advanceTimersByTime(6500);
      });
      // Must NOT poll while document.hidden is true
      const hiddenCalls = mockInvoke.mock.calls.filter(([c]) => c === "get_runtime_status").length;
      expect(hiddenCalls).toBe(initialCalls);

      // Becoming visible resumes polling
      hiddenVal = false;
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });
      const resumedCalls = mockInvoke.mock.calls.filter(([c]) => c === "get_runtime_status").length;
      expect(resumedCalls).toBeGreaterThan(initialCalls);
    } finally {
      vi.useRealTimers();
      if (originalHidden) {
        Object.defineProperty(document, "hidden", originalHidden);
      }
    }
  });

  it("positive and negative: validates cross-platform shortcut helpers", () => {
    expect(
      shortcutFromKeyboardEvent(
        { code: "MetaRight", key: "Meta", altKey: false, ctrlKey: false, metaKey: true, shiftKey: false },
        "windows"
      )
    ).toBe("RightWin");
    expect(
      shortcutFromKeyboardEvent(
        { code: "Space", key: " ", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false },
        "linux-x11"
      )
    ).toBe("Alt+Space");
    expect(validateShortcutClient("RightWin")).toBeNull();
    expect(validateShortcutClient("Ctrl+V")).toContain("conflicts with auto-paste");
    expect(validateShortcutClient("Space")).toContain("Include a modifier");
  });
});
