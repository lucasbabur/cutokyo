import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { App } from "./App.js";
import { CommandProvider } from "./commands/context.js";
import { AnnouncementProvider } from "./components/Announcer.js";
import type { BootstrapResponse } from "./contracts.js";
import { createBrowserFixtureClient } from "./fixtures/browserAdapter.js";

/** Opens the app at `hash` and returns what the menu bar's Settings item does. */
async function open(hash: string, bootstrap: Partial<BootstrapResponse> = {}) {
  const base = createBrowserFixtureClient("populated-dashboard");
  const ready = { ...(await base.getBootstrap()), ...bootstrap };
  const listeners = new Set<() => void>();
  globalThis.location.hash = hash;
  render(
    <CommandProvider
      client={{
        ...base,
        getBootstrap: async () => ready,
        onOpenSettings: (listener) => {
          listeners.add(listener);
          return () => listeners.delete(listener);
        },
      }}
    >
      <AnnouncementProvider>
        <App />
      </AnnouncementProvider>
    </CommandProvider>,
  );
  return async () => {
    await act(async () => {
      for (const listener of listeners) listener();
      await new Promise((resolve) => setTimeout(resolve, 80));
    });
  };
}

describe("Settings in the menu bar", () => {
  it("opens the Settings page", async () => {
    const choose = await open("#/dashboard");
    await screen.findByRole("heading", { name: "Overview", level: 1 });
    await choose();
    expect(globalThis.location.hash).toBe("#/settings");
    expect(
      await screen.findByRole("heading", { name: "Settings", level: 1 }),
    ).toBeTruthy();
  });

  it("stays quiet while a dialog is open", async () => {
    const choose = await open("#/sessions/session-claude-73A9");
    await userEvent.click(
      await screen.findByRole("button", { name: "Resume" }),
    );
    const dialog = await screen.findByRole("dialog");
    await choose();
    expect(globalThis.location.hash).toBe("#/sessions/session-claude-73A9");
    expect(screen.getByRole("dialog")).toBe(dialog);
  });

  it("stays quiet until setup is complete", async () => {
    const choose = await open("#/onboarding", { onboardingComplete: false });
    await screen.findByRole("heading", { name: "Set up Cutokyo" });
    const moved = vi.fn();
    globalThis.addEventListener("hashchange", moved);
    await choose();
    globalThis.removeEventListener("hashchange", moved);
    expect(moved).not.toHaveBeenCalled();
  });
});
