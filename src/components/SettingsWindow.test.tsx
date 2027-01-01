import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsWindow } from "./SettingsWindow";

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
});
