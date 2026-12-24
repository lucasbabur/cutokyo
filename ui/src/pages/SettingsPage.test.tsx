import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setAppearancePreference } from "../appearance.js";
import { CommandProvider } from "../commands/context.js";
import { AnnouncementProvider } from "../components/Announcer.js";
import type {
  CommandClient,
  DesktopSettings,
  ProxyStatus,
} from "../contracts.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import { SettingsPage } from "./SettingsPage.js";

function renderSettings(client: CommandClient) {
  return render(
    <CommandProvider client={client}>
      <AnnouncementProvider>
        <SettingsPage />
      </AnnouncementProvider>
    </CommandProvider>,
  );
}

function option(name: "Light" | "Dark" | "System") {
  return screen.getByRole("button", { name, pressed: true });
}

beforeEach(() => {
  setAppearancePreference("system");
});

afterEach(() => {
  setAppearancePreference("system");
});

describe("settings feedback", () => {
  it("drops the last confirmation when the next change fails", async () => {
    const user = userEvent.setup();
    const client = createBrowserFixtureClient("search-resume");
    renderSettings(client);
    const search = await screen.findByRole("switch", { name: "Agent search" });
    const crashes = screen.getByRole("switch", {
      name: "Toggle bounded local crash records",
    });
    // The screen-reader region keeps its last sentence; the toast must not.
    const toast = () => document.querySelector(".toast")?.textContent ?? null;

    await user.click(search);
    await waitFor(() => expect(toast()).toBe("Agent search updated."));
    vi.spyOn(client, "patchDesktopPreferences").mockRejectedValue(
      new Error("Settings could not be written"),
    );
    await user.click(crashes);
    expect((await screen.findByRole("alert")).textContent).toBe(
      "Settings could not be written",
    );
    expect(toast()).toBeNull();

    await user.click(search);
    await waitFor(() => expect(toast()).toBe("Agent search updated."));
    vi.spyOn(client, "patchSettings").mockRejectedValue(
      new Error("Settings could not be written"),
    );
    await user.click(search);
    await screen.findByRole("alert");
    expect(toast()).toBeNull();
  });

  it("lets a confirmation go by itself", async () => {
    const client = createBrowserFixtureClient("search-resume");
    renderSettings(client);
    const search = await screen.findByRole("switch", { name: "Agent search" });
    vi.useFakeTimers();
    try {
      fireEvent.click(search);
      await act(() => vi.advanceTimersByTimeAsync(1000));
      expect(document.querySelector(".toast")?.textContent).toBe(
        "Agent search updated.",
      );
      await act(() => vi.advanceTimersByTimeAsync(6000));
      expect(document.querySelector(".toast")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("clears an earlier error when an update check answers", async () => {
    const user = userEvent.setup();
    const client = createBrowserFixtureClient("search-resume");
    const check = vi
      .spyOn(client, "checkForUpdates")
      .mockRejectedValueOnce(new Error("The update server did not answer"));
    renderSettings(client);
    const button = await screen.findByRole("button", { name: "Check now" });
    await user.click(button);
    await screen.findByRole("alert");
    await user.click(button);
    await waitFor(() => expect(check).toHaveBeenCalledTimes(2));
    await screen.findByText(/^Installed \d/);
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("update check", () => {
  it("opens the release page only when a newer version was found", async () => {
    const user = userEvent.setup();
    const client = createBrowserFixtureClient(null);
    const open = vi.spyOn(client, "openReleasePage");
    renderSettings(client);
    const check = await screen.findByRole("button", { name: "Check now" });
    await user.click(check);
    await screen.findByText("Version 0.2.0 is available.");
    expect(open).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "View release" }));
    expect(open).toHaveBeenCalledTimes(1);

    open.mockRejectedValueOnce(new Error("The browser did not open."));
    await user.click(screen.getByRole("button", { name: "View release" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "The browser did not open.",
    );
  });

  it.each([
    ["current", "You have the latest version."],
    [
      "unavailable",
      "GitHub did not answer. Check your connection and try again.",
    ],
  ] as const)(
    "offers no release when the answer is %s",
    async (state, detail) => {
      const user = userEvent.setup();
      const client = createBrowserFixtureClient(null);
      vi.spyOn(client, "checkForUpdates").mockResolvedValue({
        state,
        currentVersion: "0.5.2",
        availableVersion: null,
        checkedAt: null,
        detail,
      });
      renderSettings(client);
      await user.click(
        await screen.findByRole("button", { name: "Check now" }),
      );
      await screen.findByText(detail);
      expect(screen.getByText("Installed 0.5.2")).toBeTruthy();
      expect(screen.queryByRole("button", { name: "View release" })).toBeNull();
    },
  );
});

describe("Claude MCP file", () => {
  it("saves the path and clears it when emptied", async () => {
    const client = createBrowserFixtureClient(null);
    const patch = vi.spyOn(client, "patchSettings");
    const user = userEvent.setup();
    renderSettings(client);
    const field = await screen.findByRole("textbox", {
      name: "Claude MCP file",
    });
    await user.type(field, "~/mcp.json{Enter}");
    expect(patch).toHaveBeenLastCalledWith({ claude_mcp_config: "~/mcp.json" });
    await screen.findByDisplayValue("~/mcp.json");
    await user.clear(screen.getByRole("textbox", { name: "Claude MCP file" }));
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(patch).toHaveBeenLastCalledWith({ claude_mcp_config: "" });
  });
});

describe("settings appearance preference", () => {
  it("selects an accessible segment immediately, saves only appearance, and keeps it on remount", async () => {
    const client = createBrowserFixtureClient("visual-keyboard");
    const patch = vi.fn(client.patchDesktopPreferences);
    let finishSave!: (settings: DesktopSettings) => void;
    const boundary: CommandClient = {
      ...client,
      patchDesktopPreferences: (change) => {
        void patch(change).then((settings) => finishSave(settings));
        return new Promise<DesktopSettings>((resolve) => {
          finishSave = resolve;
        });
      },
    };
    const user = userEvent.setup();
    const view = renderSettings(boundary);
    await screen.findByRole("heading", { name: "Settings" });
    await waitFor(() => expect(option("System")).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Dark" }));
    expect(option("Dark")).toBeTruthy();
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(patch).toHaveBeenCalledWith({ appearance: "dark" });
    await screen.findByText("Appearance set to dark.", {
      selector: ".success-message p",
    });
    expect((await client.getSettings()).appearance).toBe("dark");
    view.unmount();
    renderSettings(client);
    await waitFor(() => expect(option("Dark")).toBeTruthy());
  });

  it("ignores an older read after saving Dark but accepts another window's newer Light", async () => {
    const client = createBrowserFixtureClient("visual-keyboard");
    const stale = await client.getSettings();
    let finishStaleRead!: (settings: DesktopSettings) => void;
    let reads = 0;
    renderSettings({
      ...client,
      getSettings: () => {
        reads += 1;
        if (reads === 2) {
          return new Promise((resolve) => {
            finishStaleRead = resolve;
          });
        }
        return client.getSettings();
      },
    });
    const user = userEvent.setup();
    await screen.findByRole("heading", { name: "Settings" });
    const search = screen.getByRole("switch", {
      name: /agent search/i,
    });
    await user.click(search);
    await waitFor(() => expect(reads).toBe(2));
    await user.click(screen.getByRole("button", { name: "Dark" }));
    await screen.findByText("Appearance set to dark.", {
      selector: ".success-message p",
    });
    await waitFor(() => expect(reads).toBe(3));
    expect((await client.getSettings()).appearance).toBe("dark");

    await act(async () => finishStaleRead(stale));
    expect(option("Dark")).toBeTruthy();
    expect(document.documentElement.dataset.theme).toBe("dark");

    await client.patchDesktopPreferences({ appearance: "light" });
    await user.click(search);
    await waitFor(() => expect(reads).toBe(4));
    await waitFor(() => expect(option("Light")).toBeTruthy());
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("rereads a concurrent-write winner instead of restoring the old Dark choice", async () => {
    const client = createBrowserFixtureClient("appearance-dark");
    let onDisk = await client.getSettings();
    const getSettings = vi.fn(async () => structuredClone(onDisk));
    const patchDesktopPreferences = vi.fn(async () => {
      onDisk = { ...onDisk, appearance: "system" };
      return Promise.reject(
        "Desktop settings changed in another window; reload before saving.",
      );
    });
    renderSettings({ ...client, getSettings, patchDesktopPreferences });
    const user = userEvent.setup();
    await waitFor(() => expect(option("Dark")).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Light" }));
    expect(document.documentElement.dataset.theme).toBe("light");
    await screen.findByRole("alert");
    await waitFor(() => expect(option("System")).toBeTruthy());
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(screen.getByRole("alert").textContent).toContain(
      "Saved appearance is system; your light choice was not saved.",
    );
    expect(getSettings.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(patchDesktopPreferences).toHaveBeenCalledWith({
      appearance: "light",
    });
    expect(onDisk.appearance).toBe("system");
  });

  it("keeps an unconfirmed conflict preview explicit until a retry can read the winner", async () => {
    const client = createBrowserFixtureClient("appearance-dark");
    const original = await client.getSettings();
    let reads = 0;
    const getSettings = vi.fn(async (): Promise<DesktopSettings> => {
      reads += 1;
      if (reads === 2) throw new Error("Temporary settings read failure");
      return { ...original, appearance: reads === 1 ? "dark" : "system" };
    });
    renderSettings({
      ...client,
      getSettings,
      patchDesktopPreferences: () =>
        Promise.reject(
          new Error(
            "Desktop settings changed in another window; reload before saving.",
          ),
        ),
    });
    const user = userEvent.setup();
    await waitFor(() => expect(option("Dark")).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Light" }));
    await screen.findByText(/temporary preview, not a saved choice/i, {
      selector: ".form-error span",
    });
    expect(
      screen
        .getByRole("button", { name: "Light" })
        .getAttribute("aria-disabled"),
    ).toBe("true");
    await user.click(
      screen.getByRole("button", { name: "Retry reading saved appearance" }),
    );
    await waitFor(() => expect(option("System")).toBeTruthy());
    expect(reads).toBeGreaterThanOrEqual(3);
    expect(
      screen.queryByRole("button", { name: "Retry reading saved appearance" }),
    ).toBeNull();
  });

  it("reverts the selected state and theme if saving fails, with an announced error", async () => {
    const client = createBrowserFixtureClient("appearance-save-error");
    const user = userEvent.setup();
    let failSave = () => {};
    const saveMayFail = new Promise<void>((resolve) => {
      failSave = resolve;
    });
    renderSettings({
      ...client,
      patchDesktopPreferences: async (patch) => {
        await saveMayFail;
        return client.patchDesktopPreferences(patch);
      },
    });
    await waitFor(() => expect(option("System")).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Dark" }));
    expect(document.documentElement.dataset.theme).toBe("dark");
    failSave();
    await screen.findByText(/Could not save appearance/, {
      selector: ".form-error span",
    });
    expect(option("System")).toBeTruthy();
    expect(document.documentElement.dataset.theme).toBe("light");
    expect((await client.getSettings()).appearance).toBe("system");
  });

  it("restores the previously saved override rather than System after a failed save", async () => {
    const client = createBrowserFixtureClient("appearance-dark");
    let failSave = (_: Error) => {};
    renderSettings({
      ...client,
      patchDesktopPreferences: () =>
        new Promise((_, reject) => {
          failSave = reject;
        }),
    });
    const user = userEvent.setup();
    await waitFor(() => expect(option("Dark")).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Light" }));
    expect(document.documentElement.dataset.theme).toBe("light");
    failSave(new Error("Disk is read-only"));
    await screen.findByText(/Disk is read-only/, {
      selector: ".form-error span",
    });
    expect(option("Dark")).toBeTruthy();
    expect(document.documentElement.dataset.theme).toBe("dark");
  });
});

describe("proxy capture without guardrails", () => {
  it("locks mutation synchronously, blocks busy dismissal, and keeps failure inside the dialog", async () => {
    const client = createBrowserFixtureClient("proxy-capture-consent");
    let fail!: (error: Error) => void;
    const activate = vi.fn(
      () =>
        new Promise<ProxyStatus>((_, reject) => {
          fail = reject;
        }),
    );
    renderSettings({
      ...client,
      getProxyStatus: async () => ({
        ...(await client.getProxyStatus()),
        proxyStatus: "inactive",
      }),
      setProxyEnabled: activate,
    });
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "Enable proxy" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Enable local proxy capture?",
    });
    await screen.findByText("Local redaction");
    const confirm = screen.getByRole("button", {
      name: "I understand — enable proxy",
    }) as HTMLButtonElement;
    act(() => {
      confirm.click();
      confirm.click();
    });
    expect(activate).toHaveBeenCalledTimes(1);
    expect(activate).toHaveBeenCalledWith(true, "proxy-consent:73A9");
    expect(
      (
        screen.getByRole("button", {
          name: "Close dialog",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(
      (screen.getByRole("button", { name: "Not now" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBe(dialog);
    await act(async () =>
      fail(new Error("Synthetic listener could not start")),
    );
    expect(within(dialog).getByRole("alert").textContent).toContain(
      "Synthetic listener could not start",
    );
    expect(
      (
        screen.getByRole("button", {
          name: "I understand — enable proxy",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    await user.click(screen.getByRole("button", { name: "Not now" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(activate).toHaveBeenCalledTimes(1);
  });

  it("clears a persisted request without claiming an unavailable listener was stopped", async () => {
    const client = createBrowserFixtureClient("proxy-capture-consent");
    let requested = true;
    const activate = vi.fn(async (enabled: boolean, token: string | null) => {
      const status = await client.setProxyEnabled(enabled, token);
      requested = enabled;
      return status;
    });
    renderSettings({
      ...client,
      getProxyStatus: async () => ({
        ...(await client.getProxyStatus()),
        proxyEnabled: requested,
      }),
      setProxyEnabled: activate,
    });
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "Clear proxy request" }),
    );
    expect(activate).toHaveBeenCalledWith(false, null);
    await screen.findByText(
      "Proxy capture request cleared; no listener was running.",
      { selector: ".success-message p" },
    );
    expect((await client.getProxyStatus()).proxyStatus).toBe("unavailable");
    expect((await client.getSettings()).proxy_enabled).toBe(false);
    expect(screen.queryByText("Proxy capture stopped.")).toBeNull();
  });

  it("hides proxy controls and guard switches while this build has no proxy", async () => {
    const client = createBrowserFixtureClient("proxy-capture-consent");
    const activate = vi.fn(client.setProxyEnabled);
    renderSettings({ ...client, setProxyEnabled: activate });
    await screen.findByRole("heading", { name: "Settings" });
    expect(screen.queryByRole("switch", { name: /guard/i })).toBeNull();
    expect(screen.queryByText(/Proxy capture/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Enable proxy" })).toBeNull();
    expect(activate).not.toHaveBeenCalled();
    expect((await client.getProxyStatus()).proxyStatus).toBe("unavailable");
  });
});
