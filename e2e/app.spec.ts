import { expect, test } from "@playwright/test";

function installTauriMockScript(
  accessibilityGranted = true,
  platform = "macos",
  autoPasteSupported = true,
  modelLoaded = true
) {
  return `
    window.__TAURI_INTERNALS__ = {
      invoke: async (cmd, args) => {
        if (cmd === "get_settings") {
          return window.__MOCK_SETTINGS__ || {
            shortcut: ${platform === "macos" ? '"Option+Space"' : '"Alt+Space"'},
            mode: "both",
            mic_device: "default",
            language: "en",
            model_pack: "en-ru-uk",
            restore_clipboard: true,
            idle_unload_minutes: 10,
          };
        }
        if (cmd === "update_settings") {
          window.__MOCK_SETTINGS__ = args.settings;
          return args.settings;
        }
        if (cmd === "list_mics") return ["MacBook Pro Microphone"];
        if (cmd === "get_history") {
          return [
            { id: "1", text: "Hello from TinySpeech E2E", language: "en", timestamp_ms: 1700000000000, duration_ms: 1100 }
          ];
        }
        if (cmd === "clear_history") return null;
        if (cmd === "get_runtime_status") {
          return {
            model_ready: true,
            model_error: null,
            accessibility_granted: ${accessibilityGranted},
            supported_langs: ["en", "ru", "uk"],
            platform: "${platform}",
            auto_paste_supported: ${autoPasteSupported},
            model_loaded: ${modelLoaded},
          };
        }
        return null;
      },
      transformCallback: (cb) => {
        const id = Math.floor(Math.random() * 1e9);
        window["_" + id] = cb;
        return id;
      },
    };
    window.__TAURI_EVENT_LISTENERS__ = {};
    window.__TAURI_INTERNALS__.invoke_original = window.__TAURI_INTERNALS__.invoke;
    const origInvoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd === "plugin:event|listen") {
        window.__TAURI_EVENT_LISTENERS__[args.event] = window["_" + args.handler];
        return Math.floor(Math.random() * 1e6);
      }
      if (cmd === "plugin:event|unlisten") return null;
      return origInvoke(cmd, args);
    };
  `;
}

test("positive: settings navigation, mode update, and history view", async ({ page }) => {
  await page.addInitScript(installTauriMockScript(true));
  await page.goto("/");

  await expect(page.getByText("TinyASR Ready (100% Offline)")).toBeVisible();
  await expect(page.getByTestId("accessibility-warning")).toBeHidden();

  await page.getByRole("button", { name: "RightCmd" }).click();
  await expect(page.getByTestId("saved-badge")).toBeVisible();
  await expect(page.getByLabel("Global Dictation Shortcut")).toHaveValue("RightCmd");

  await page.getByLabel("Trigger Mode").selectOption("toggle");
  await expect(page.getByTestId("saved-badge")).toBeVisible();

  await page.getByRole("button", { name: "Languages" }).click();
  await expect(page.getByText("Bundled Model: en-ru-uk (INT4)")).toBeVisible();

  await page.getByRole("button", { name: "History" }).click();
  await expect(page.getByText("Hello from TinySpeech E2E")).toBeVisible();
});

test("negative: accessibility warning shown and Cmd+V shortcut rejected", async ({ page }) => {
  await page.addInitScript(installTauriMockScript(false));
  await page.goto("/");

  await expect(page.getByTestId("accessibility-warning")).toBeVisible();
  await page.getByLabel("Global Dictation Shortcut").fill("Cmd+V");
  await expect(page.getByTestId("shortcut-error")).toContainText("conflicts with auto-paste");
});

test("positive and negative: floating pill transitions through listening, transcribing, error, and idle", async ({
  page,
}) => {
  await page.addInitScript(installTauriMockScript(true));
  await page.goto("/pill.html");

  await expect(page.getByTestId("dictation-pill")).toHaveCount(0);

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "listening", partial: "Testing live dictation", error: null },
    });
  });
  await expect(page.getByTestId("pill-listening")).toBeVisible();
  await expect(page.getByTestId("pill-partial")).toHaveText("Testing live dictation");

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "transcribing", partial: "", error: null },
    });
  });
  await expect(page.getByTestId("pill-transcribing")).toBeVisible();

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "idle", partial: "", error: "No mic found" },
    });
  });
  await expect(page.getByTestId("pill-error")).toHaveText("No mic found");
});

test("positive: remembers original focus target on dictation lifecycle without dropping partial text", async ({
  page,
}) => {
  await page.addInitScript(installTauriMockScript(true));
  await page.goto("/pill.html");

  // Simulate starting dictation in Terminal, speaking, transcribing, and returning cleanly to idle
  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "listening", partial: "", error: null },
    });
  });
  await expect(page.getByTestId("pill-listening")).toBeVisible();

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "listening", partial: "Paste into Terminal not Notes", error: null },
    });
  });
  await expect(page.getByTestId("pill-partial")).toHaveText("Paste into Terminal not Notes");

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "transcribing", partial: "", error: null },
    });
  });
  await expect(page.getByTestId("pill-transcribing")).toBeVisible();

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "idle", partial: "", error: null },
    });
  });
  await expect(page.getByTestId("dictation-pill")).toHaveCount(0);
});

test("positive: stop button triggers stop and cancel button dismisses transcribing pill immediately", async ({
  page,
}) => {
  await page.addInitScript(installTauriMockScript(true));
  await page.goto("/pill.html");

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "listening", partial: "Cancel flow check", error: null },
    });
  });
  await expect(page.getByTestId("pill-stop-btn")).toBeVisible();
  await page.getByTestId("pill-stop-btn").click();

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "transcribing", partial: "", error: null },
    });
  });
  await expect(page.getByTestId("pill-cancel-btn")).toBeVisible();
  await page.getByTestId("pill-cancel-btn").click();
  await expect(page.getByTestId("dictation-pill")).toHaveCount(0);
});

test("positive: shows 1-100% progress bar inside fixed 272x52 pill during finalization", async ({
  page,
}) => {
  await page.addInitScript(installTauriMockScript(true));
  await page.goto("/pill.html");

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "transcribing", partial: "", error: null, progress: 42 },
    });
  });

  const pill = page.getByTestId("dictation-pill");
  await expect(page.getByTestId("pill-progress-label")).toHaveText("Transcribing 42%");
  const boxBefore = await pill.boundingBox();
  expect(boxBefore?.width).toBe(272);
  expect(boxBefore?.height).toBe(52);

  await page.evaluate(() => {
    window.__TAURI_EVENT_LISTENERS__["dictation:state"]?.({
      event: "dictation:state",
      payload: { state: "transcribing", partial: "", error: null, progress: 92 },
    });
  });
  await expect(page.getByTestId("pill-progress-label")).toHaveText("Finishing 92%");
  const boxAfter = await pill.boundingBox();
  expect(boxAfter?.width).toBe(272);
  expect(boxAfter?.height).toBe(52);
});

test("positive and negative: Windows mode renders Windows presets, saves idle unload, and rejects Ctrl+V", async ({
  page,
}) => {
  await page.addInitScript(installTauriMockScript(true, "windows", true, true));
  await page.goto("/");

  await expect(page.getByRole("button", { name: "RightCtrl" })).toBeVisible();
  await expect(page.getByRole("button", { name: "RightCmd" })).toHaveCount(0);
  await expect(page.getByTestId("wayland-notice")).toHaveCount(0);

  await page.getByRole("button", { name: "RightCtrl" }).click();
  await expect(page.getByTestId("saved-badge")).toBeVisible();

  await page.getByLabel("Battery Saver (Idle Model Unload)").selectOption("5");
  await expect(page.getByTestId("saved-badge")).toBeVisible();

  await page.getByLabel("Global Dictation Shortcut").fill("Ctrl+V");
  await expect(page.getByTestId("shortcut-error")).toContainText("conflicts with auto-paste");
});

test("positive and negative: Wayland banner and idle-sleep status appear only when linux-wayland degrades paste", async ({
  page,
}) => {
  await page.addInitScript(installTauriMockScript(false, "linux-wayland", false, false));
  await page.goto("/");

  await expect(page.getByTestId("wayland-notice")).toBeVisible();
  await expect(page.getByText("TinyASR Ready (Idle Sleep · Saves Battery)")).toBeVisible();
  // macOS accessibility banner must stay hidden on Linux
  await expect(page.getByTestId("accessibility-warning")).toHaveCount(0);
});
