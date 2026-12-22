import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { CommandProvider } from "../commands/context.js";
import type { CommandClient } from "../contracts.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import {
  FIXTURE_PASSKEY,
  FIXTURE_RECOVERY_KEY,
} from "../fixtures/encryption.js";
import { AnnouncementProvider } from "./Announcer.js";
import { EncryptionControls } from "./EncryptionControls.js";
import { VaultGate } from "./VaultGate.js";

/** Whether the gate, or anything else, hides the element. */
const isHidden = (element: HTMLElement) => element.closest("[hidden]") !== null;

function setup(client: CommandClient) {
  const onChanged = vi.fn();
  render(
    <CommandProvider client={client}>
      <AnnouncementProvider>
        <VaultGate>
          <input aria-label="Unsaved edit" />
          <EncryptionControls onChanged={onChanged} />
        </VaultGate>
      </AnnouncementProvider>
    </CommandProvider>,
  );
  return { user: userEvent.setup(), onChanged };
}

describe("encryption", () => {
  it("is off until the user chooses a passkey and saves the recovery key", async () => {
    const client = createBrowserFixtureClient("search-resume");
    const { user, onChanged } = setup(client);
    await user.click(await screen.findByRole("button", { name: "Turn on…" }));
    const encrypt = screen.getByRole("button", { name: "Encrypt history" });
    await user.type(screen.getByLabelText("Passkey"), "short");
    await user.type(screen.getByLabelText("Repeat the passkey"), "short");
    expect(encrypt).toHaveProperty("disabled", true);
    await user.type(screen.getByLabelText("Passkey"), " no more");
    expect(isHidden(screen.getByText("The two passkeys differ."))).toBe(false);
    expect(encrypt).toHaveProperty("disabled", true);
    await user.type(screen.getByLabelText("Repeat the passkey"), " no more");
    await user.click(encrypt);

    expect(isHidden(await screen.findByText(FIXTURE_RECOVERY_KEY))).toBe(false);
    expect(onChanged).toHaveBeenCalled();
    const done = screen.getByRole("button", { name: "Done" });
    expect(done).toHaveProperty("disabled", true);
    await user.click(screen.getByLabelText("I saved the recovery key."));
    await user.click(done);
    expect(screen.queryByText(FIXTURE_RECOVERY_KEY)).toBeNull();
    expect(isHidden(await screen.findByText(/It locks on/))).toBe(false);
  });

  it("forgets a failed attempt once it is cancelled", async () => {
    const client = createBrowserFixtureClient("search-resume");
    const { user } = setup(client);
    vi.spyOn(client, "turnOnEncryption").mockRejectedValue(
      new Error("another program is reading history"),
    );
    await user.click(await screen.findByRole("button", { name: "Turn on…" }));
    await user.type(screen.getByLabelText("Passkey"), FIXTURE_PASSKEY);
    await user.type(
      screen.getByLabelText("Repeat the passkey"),
      FIXTURE_PASSKEY,
    );
    await user.click(screen.getByRole("button", { name: "Encrypt history" }));
    await screen.findByRole("alert");
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("covers the app while locked and gives an unsaved edit back", async () => {
    const client = createBrowserFixtureClient("search-resume");
    await client.turnOnEncryption(FIXTURE_PASSKEY);
    const { user } = setup(client);
    await user.type(screen.getByLabelText("Unsaved edit"), "draft");
    await user.click(await screen.findByRole("button", { name: "Lock now" }));
    expect(
      isHidden(
        await screen.findByRole("heading", { name: "Your history is locked" }),
      ),
    ).toBe(false);
    expect(isHidden(screen.getByLabelText("Unsaved edit"))).toBe(true);

    await user.type(screen.getByLabelText("Passkey"), "wrong{Enter}");
    expect((await screen.findByRole("alert")).textContent).toBe(
      "the passkey is not correct",
    );
    await user.type(screen.getByLabelText("Passkey"), FIXTURE_PASSKEY);
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(isHidden(screen.getByLabelText("Unsaved edit"))).toBe(false),
    );
    expect(screen.getByLabelText("Unsaved edit")).toHaveProperty(
      "value",
      "draft",
    );
    const lockAgain = await screen.findByRole("button", { name: "Lock now" });
    expect(isHidden(lockAgain)).toBe(false);
  });

  it("notices by itself that the 24 hours are over", async () => {
    const client = createBrowserFixtureClient("search-resume");
    setup(client);
    await screen.findByRole("button", { name: "Turn on…" });
    vi.spyOn(client, "getEncryptionStatus").mockResolvedValue({
      state: "locked",
    });
    act(() => void globalThis.dispatchEvent(new Event("focus")));
    expect(
      isHidden(
        await screen.findByRole("heading", { name: "Your history is locked" }),
      ),
    ).toBe(false);
  });

  it("replaces a forgotten passkey with the recovery key", async () => {
    const client = createBrowserFixtureClient("locked-history");
    const { user } = setup(client);
    await user.click(
      await screen.findByRole("button", { name: "Forgot the passkey?" }),
    );
    await user.type(
      screen.getByLabelText("Recovery key"),
      FIXTURE_RECOVERY_KEY,
    );
    await user.type(screen.getByLabelText("New passkey"), "brand new one");
    await user.click(
      screen.getByRole("button", { name: "Unlock for 24 hours" }),
    );
    await waitFor(() =>
      expect(isHidden(screen.getByLabelText("Unsaved edit"))).toBe(false),
    );
    await client.lockHistory();
    await expect(client.unlockHistory("brand new one")).resolves.toMatchObject({
      state: "unlocked",
    });
  });
});
