import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { App } from "./App.js";
import { CommandProvider } from "./commands/context.js";
import { AnnouncementProvider } from "./components/Announcer.js";
import { VaultGate } from "./components/VaultGate.js";
import type { CommandClient } from "./contracts.js";
import { createBrowserFixtureClient } from "./fixtures/browserAdapter.js";

function open(
  hash: string,
  client: CommandClient = createBrowserFixtureClient("populated-dashboard"),
) {
  globalThis.location.hash = hash;
  render(
    <CommandProvider client={client}>
      <AnnouncementProvider>
        <VaultGate>
          <App />
        </VaultGate>
      </AnnouncementProvider>
    </CommandProvider>,
  );
}

/** Lets the hash change, the new page render and its focus frames run. */
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 80));
  });
}

async function press(keys = "{Control>}k{/Control}") {
  await userEvent.keyboard(keys);
  await settle();
}

const searchField = () =>
  screen.queryByRole("searchbox", { name: "Search session content" });

describe("search shortcut", () => {
  it.each([
    ["#/dashboard", "Overview"],
    ["#/metrics", "Metrics"],
    ["#/inventory", "Agent tools"],
    ["#/health", "Health"],
    ["#/data", "Data controls"],
    ["#/settings", "Settings"],
    ["#/onboarding", "Manage capture"],
    ["#/sessions/session-claude-73A9", "Reconcile usage capture"],
  ])("opens Sessions from %s and focuses the search", async (hash, heading) => {
    open(hash);
    await screen.findByRole("heading", { name: heading, level: 1 });
    await settle();
    const focused: EventTarget[] = [];
    const onFocus = (event: FocusEvent) => focused.push(event.target!);
    document.addEventListener("focusin", onFocus);
    await press();
    document.removeEventListener("focusin", onFocus);
    expect(globalThis.location.hash).toBe("#/sessions");
    // Straight to the field: a stop at the heading would lose typed letters.
    expect(focused).toEqual([searchField()]);
    expect(searchField()).not.toBeNull();
    expect(document.activeElement).toBe(searchField());
  });

  it("focuses and selects the search when Sessions is already open", async () => {
    open("#/sessions");
    await screen.findByRole("heading", { name: "Sessions", level: 1 });
    const field = searchField() as HTMLInputElement;
    fireEvent.change(field, { target: { value: "needle" } });
    screen.getByRole("button", { name: "Codex" }).focus();
    await press("{Meta>}k{/Meta}");
    expect(document.activeElement).toBe(field);
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 6]);
  });

  it("stays quiet while a dialog is open", async () => {
    open("#/sessions/session-claude-73A9");
    await userEvent.click(
      await screen.findByRole("button", { name: "Resume" }),
    );
    const dialog = await screen.findByRole("dialog");
    await press();
    expect(globalThis.location.hash).toBe("#/sessions/session-claude-73A9");
    expect(screen.getByRole("dialog")).toBe(dialog);
    expect(dialog.contains(document.activeElement)).toBe(true);
  });

  it("stays quiet until setup is complete", async () => {
    const base = createBrowserFixtureClient("populated-dashboard");
    const bootstrap = await base.getBootstrap();
    open("#/onboarding", {
      ...base,
      getBootstrap: async () => ({ ...bootstrap, onboardingComplete: false }),
    });
    await screen.findByRole("heading", { name: "Set up Cutokyo" });
    // The app would come straight back to setup, so watch for any move at all.
    const moved = vi.fn();
    globalThis.addEventListener("hashchange", moved);
    await press();
    globalThis.removeEventListener("hashchange", moved);
    expect(moved).not.toHaveBeenCalled();
  });

  it("stays quiet while history is locked", async () => {
    const base = createBrowserFixtureClient("populated-dashboard");
    const status = await base.getEncryptionStatus();
    open("#/dashboard", {
      ...base,
      getEncryptionStatus: async () => ({ ...status, state: "locked" }),
    });
    await screen.findByRole("heading", { name: "Your history is locked" });
    await settle();
    await press();
    expect(globalThis.location.hash).toBe("#/dashboard");
  });

  it("leaves the keys to a control that already handled them", async () => {
    open("#/dashboard");
    const heading = await screen.findByRole("heading", {
      name: "Overview",
      level: 1,
    });
    const handled = vi.fn((event: Event) => event.preventDefault());
    heading.addEventListener("keydown", handled);
    heading.focus();
    await press();
    expect(handled).toHaveBeenCalled();
    expect(globalThis.location.hash).toBe("#/dashboard");
  });

  it("keeps Ctrl+K as a text key on a Mac, where Cmd+K searches", async () => {
    const platform = vi.spyOn(navigator, "platform", "get");
    platform.mockReturnValue("MacIntel");
    try {
      open("#/inventory");
      const field = await screen.findByRole("searchbox");
      field.focus();
      await press();
      expect(globalThis.location.hash).toBe("#/inventory");
      expect(document.activeElement).toBe(field);
      await press("{Meta>}k{/Meta}");
      expect(globalThis.location.hash).toBe("#/sessions");
      expect(document.activeElement).toBe(searchField());
    } finally {
      platform.mockRestore();
    }
  });

  it("asks before it drops unsaved edits, and forgets a cancelled search", async () => {
    open("#/inventory", createBrowserFixtureClient("mcp-plugin-inventory"));
    await userEvent.click(
      await screen.findByRole("button", { name: /^protocol-check/ }),
    );
    fireEvent.change(
      await screen.findByRole("textbox", { name: "Source content" }),
      { target: { value: "# Unsaved content" } },
    );
    await press();
    await userEvent.click(
      within(
        await screen.findByRole("dialog", { name: "Discard unsaved changes?" }),
      ).getByRole("button", { name: "Keep editing" }),
    );
    expect(globalThis.location.hash).toBe("#/inventory");
    expect(screen.getByDisplayValue("# Unsaved content")).toBeTruthy();

    await userEvent.click(screen.getByRole("link", { name: "Sessions" }));
    await userEvent.click(
      await screen.findByRole("button", { name: "Discard changes" }),
    );
    await settle();
    expect(document.activeElement).toBe(
      screen.getByRole("heading", { name: "Sessions", level: 1 }),
    );
  });
});
