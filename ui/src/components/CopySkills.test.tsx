import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { CommandProvider } from "../commands/context.js";
import type { CommandClient, Harness } from "../contracts.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import { InventoryPage } from "../pages/InventoryPage.js";
import { AnnouncementProvider } from "./Announcer.js";
import { CopySkills } from "./CopySkills.js";

const missingFrom = (harness: string) =>
  screen.queryByRole("button", {
    name: `Install protocol-check in ${harness}`,
    hidden: true,
  });

/** Copies from OpenCode to Codex and Antigravity, where `readOnly` refuse writes. */
async function copyWithFailures(readOnly: readonly Harness[]) {
  const user = userEvent.setup();
  const fixture = createBrowserFixtureClient("mcp-plugin-inventory");
  const getInventory = vi.fn(fixture.getInventory);
  const copySkills: CommandClient["copySkills"] = async (from, to, apply) => {
    if (!apply) return fixture.copySkills(from, to, false);
    const refused = await fixture.copySkills(from, readOnly, false);
    const written = await fixture.copySkills(
      from,
      to.filter((harness) => !readOnly.includes(harness)),
      true,
    );
    return {
      ...written,
      actions: [
        ...written.actions,
        ...refused.actions.map((action) => ({
          ...action,
          status: "failed" as const,
          message: "Destination is read-only",
        })),
      ],
    };
  };
  render(
    <CommandProvider client={{ ...fixture, getInventory, copySkills }}>
      <AnnouncementProvider>
        <InventoryPage />
      </AnnouncementProvider>
    </CommandProvider>,
  );
  await user.click(await screen.findByRole("button", { name: "Copy skills" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "Copy skills" }),
  );
  await user.selectOptions(
    dialog.getByRole("combobox", { name: "Copy from" }),
    "opencode",
  );
  for (const [name, wanted] of [
    [/Claude Code/, false],
    [/Codex/, true],
    [/Antigravity/, true],
  ] as const) {
    const box = dialog.getByRole<HTMLInputElement>("checkbox", { name });
    if (box.checked !== wanted) await user.click(box);
  }
  expect(missingFrom("Codex")).toBeTruthy();
  await user.click(
    await dialog.findByRole("button", { name: /^Copy \d+ skills?$/ }),
  );
  return {
    user,
    dialog,
    getInventory,
    alert: await dialog.findByRole("alert"),
  };
}

describe("copying skills when some copies fail", () => {
  it.each(["the Close button", "the header button", "Escape"])(
    "lists what was copied once closed with %s",
    async (way) => {
      const { user, dialog, getInventory, alert } = await copyWithFailures([
        "antigravity",
      ]);
      expect(alert.textContent).toMatch(/The others were written\.$/);
      const reads = getInventory.mock.calls.length;
      if (way === "Escape") await user.keyboard("{Escape}");
      else
        await user.click(
          dialog.getByRole("button", {
            name: way === "the Close button" ? "Close" : "Close dialog",
          }),
        );
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      await waitFor(() =>
        expect(getInventory.mock.calls.length).toBe(reads + 1),
      );
      await waitFor(() => expect(missingFrom("Codex")).toBeNull());
      expect(missingFrom("Antigravity")).toBeTruthy();
      // Only what was written is announced as copied.
      const receipts = await screen.findAllByText(/^Copied /);
      for (const receipt of receipts)
        expect(receipt.textContent).toMatch(
          /^Copied \d+ skills? to Codex\. Restart the agent to load them\.$/,
        );
    },
  );

  it("claims nothing was written when every copy failed", async () => {
    const { user, dialog, alert } = await copyWithFailures([
      "codex",
      "antigravity",
    ]);
    expect(alert.textContent).toMatch(/copies failed\.$/);
    await user.click(dialog.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.queryByText(/^Copied /)).toBeNull();
  });

  it("says there was nothing to copy when the skills matched meanwhile", async () => {
    const user = userEvent.setup();
    const fixture = createBrowserFixtureClient("mcp-plugin-inventory");
    const onComplete = vi.fn();
    render(
      <CommandProvider
        client={{
          ...fixture,
          copySkills: async (from, to, apply) => {
            const plan = await fixture.copySkills(from, to, false);
            return apply ? { ...plan, actions: [] } : plan;
          },
        }}
      >
        <CopySkills
          present={new Set<Harness>(["codex"])}
          onClose={() => undefined}
          onComplete={onComplete}
        />
      </CommandProvider>,
    );
    await user.selectOptions(
      screen.getByRole("combobox", { name: "Copy from" }),
      "opencode",
    );
    await user.click(
      await screen.findByRole("button", { name: /^Copy \d+ skills?$/ }),
    );
    await waitFor(() =>
      expect(onComplete).toHaveBeenCalledWith(
        "Nothing to copy. The skills match.",
      ),
    );
  });
});
