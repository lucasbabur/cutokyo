import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";

import { CommandProvider } from "../commands/context.js";
import { AnnouncementProvider } from "../components/Announcer.js";
import { AppShell } from "../components/AppShell.js";
import type { ActionReceipt, CommandClient } from "../contracts.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import { DashboardPage } from "./DashboardPage.js";
import { HealthPage } from "./HealthPage.js";
import { InventoryPage } from "./InventoryPage.js";
import { OnboardingPage } from "./OnboardingPage.js";
import { SessionsPage } from "./SessionsPage.js";

function renderWithClient(client: CommandClient, node: ReactNode) {
  return render(
    <CommandProvider client={client}>
      <AnnouncementProvider>{node}</AnnouncementProvider>
    </CommandProvider>,
  );
}

function deferred() {
  let resolve!: () => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<void>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

/** Holds each preview until the test answers it. */
function heldPreviews(
  base: CommandClient,
  command: "previewResume" | "previewSessionDeletion" | "getSessionMarkdown",
) {
  const answers: ReturnType<typeof deferred>[] = [];
  const client: CommandClient = {
    ...base,
    [command]: async (id: string) => {
      const preview = await base[command](id);
      const answer = deferred();
      answers.push(answer);
      await answer.promise;
      return preview;
    },
  };
  return { answers, client };
}

describe("desktop route components", () => {
  it("lists the warnings of the page in its panel", async () => {
    const base = createBrowserFixtureClient("populated-dashboard");
    const dashboard = await base.getDashboard();
    const notice = "Synthetic overview warning.";
    const bootstrap = await base.getBootstrap();
    renderWithClient(
      {
        ...base,
        getDashboard: async () => ({
          ...dashboard,
          meta: { ...dashboard.meta, freshness: "partial", notices: [notice] },
        }),
      },
      <AppShell bootstrap={bootstrap} currentPath="/dashboard">
        <DashboardPage />
      </AppShell>,
    );
    const trigger = await screen.findByRole("button", { name: /Warnings/ });
    await waitFor(() => expect(trigger.textContent).toContain("1"));
    await userEvent.click(trigger);
    const panel = screen.getByRole("region", { name: "Warnings for Overview" });
    expect(panel.textContent).toContain(notice);
    expect(panel.textContent).toContain("Partial data");
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("region", { name: /Warnings for/ })).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it.each([
    ["Agent tools", <InventoryPage key="tools" />],
    ["Sessions", <SessionsPage key="sessions" sessionId={null} />],
  ])("never autocorrects what is typed to search %s", async (_, page) => {
    renderWithClient(createBrowserFixtureClient("populated-dashboard"), page);
    const field = await screen.findByRole("searchbox");
    expect(field.getAttribute("autocorrect")).toBe("off");
    expect(field.getAttribute("spellcheck")).toBe("false");
  });

  it("moves focus to a route heading that renders after loading", async () => {
    const client = createBrowserFixtureClient("health-degraded");
    const bootstrap = await client.getBootstrap();
    const shell = (path: "/dashboard" | "/health") => (
      <CommandProvider client={client}>
        <AnnouncementProvider>
          <AppShell bootstrap={bootstrap} currentPath={path}>
            {path === "/health" ? <HealthPage /> : <DashboardPage />}
          </AppShell>
        </AnnouncementProvider>
      </CommandProvider>
    );
    const view = render(shell("/dashboard"));
    await screen.findByRole("heading", { name: "Overview" });
    expect(document.activeElement).toBe(document.body);
    view.rerender(shell("/health"));
    const heading = await screen.findByRole("heading", {
      name: "Health",
    });
    await waitFor(() => expect(document.activeElement).toBe(heading));
  });

  it("renders chart totals, raw values, uncertainty, and absent context consistently", async () => {
    renderWithClient(
      createBrowserFixtureClient("populated-dashboard"),
      <DashboardPage />,
    );
    await screen.findByRole("heading", { name: "Overview" });
    const table = screen.getByRole("table", {
      name: "Raw values used by the token usage chart",
    });
    expect(within(table).getByText("184,200")).toBeTruthy();
    expect(within(table).getByText("42,810")).toBeTruthy();
    expect(within(table).getByText("227,010")).toBeTruthy();
    expect(screen.queryByText("Absent, not zero")).toBeNull();
    expect(screen.queryByText("Request composition")).toBeNull();
    expect(screen.queryByText("OBSERVED", { exact: false })).toBeNull();
    const quota = screen.getByRole("meter", {
      name: "Claude 5-hour window remaining",
    });
    expect(quota.getAttribute("aria-valuenow")).toBe("72");
    expect(screen.getByText("Unknown")).toBeTruthy();
    expect(
      screen.getByRole("article", {
        // The OpenCode model has no known price, so the real cost is higher.
        name: "Estimated cost (USD) ≥ $0.63",
      }),
    ).toBeTruthy();
  });

  it("says how many conflicts the Overview leaves out", async () => {
    const base = createBrowserFixtureClient("populated-dashboard");
    const dashboard = await base.getDashboard();
    const note = /^Showing the newest/;
    const show = (conflictCount: number) =>
      renderWithClient(
        {
          ...base,
          getDashboard: async () => ({ ...dashboard, conflictCount }),
        },
        <DashboardPage />,
      );
    const all = show(1);
    await screen.findByRole("heading", { name: "Overlapping sources" });
    expect(screen.queryByText(note)).toBeNull();
    all.unmount();
    show(1_234);
    expect((await screen.findByText(note)).textContent).toBe(
      "Showing the newest 1 of 1,234 sessions.",
    );
  });

  it("counts every stored session and marks only a partial cost", async () => {
    const base = createBrowserFixtureClient("populated-dashboard");
    const dashboard = await base.getDashboard();
    const priced = dashboard.harnesses[0]!;
    renderWithClient(
      {
        ...base,
        getDashboard: async () => ({
          ...dashboard,
          harnesses: [{ ...priced, sessions: 12_345 }],
        }),
      },
      <DashboardPage />,
    );
    const totals = await screen.findByRole("region", { name: "Totals" });
    expect(within(totals).getByText("Sessions")).toBeTruthy();
    expect(within(totals).getByText("12,345")).toBeTruthy();
    expect(
      screen.getByRole("article", { name: /^Estimated cost \(USD\) \$/ }),
    ).toBeTruthy();
  });

  it("shows a useful history-empty state instead of fake zero analytics", async () => {
    renderWithClient(
      createBrowserFixtureClient("empty-history"),
      <SessionsPage sessionId={null} />,
    );
    await screen.findByRole("heading", { name: "Sessions" });
    expect(await screen.findByText("No sessions yet")).toBeTruthy();
    expect(
      screen.getByRole("link", { name: "Review capture setup" }),
    ).toBeTruthy();
  });

  it("searches one session without a per-row coverage badge", async () => {
    const user = userEvent.setup();
    renderWithClient(
      createBrowserFixtureClient("search-resume"),
      <SessionsPage sessionId={null} />,
    );
    const search = await screen.findByRole("searchbox", {
      name: "Search session content",
    });
    await user.type(search, "JEV exact resume needle 73A9");
    await waitFor(() => {
      expect(screen.getByText("1 session")).toBeTruthy();
    });
    expect(
      screen.getByRole("link", { name: "Reconcile usage capture" }),
    ).toBeTruthy();
    expect(screen.queryByText("complete")).toBeNull();
  });

  it("moves focus to content search with the advertised keyboard shortcut", async () => {
    const user = userEvent.setup();
    const client = createBrowserFixtureClient("search-resume");
    renderWithClient(
      client,
      <AppShell bootstrap={await client.getBootstrap()} currentPath="/sessions">
        <SessionsPage sessionId={null} />
      </AppShell>,
    );
    const search = await screen.findByRole("searchbox", {
      name: "Search session content",
    });
    const harness = screen.getByRole("button", { name: "Codex" });
    harness.focus();
    await user.keyboard("{Control>}k{/Control}");
    expect(document.activeElement).toBe(search);
    expect(search.getAttribute("aria-keyshortcuts")).toBe("Control+K Meta+K");
  });

  it("confirms the exact native target and restores focus after cancel", async () => {
    const user = userEvent.setup();
    renderWithClient(
      createBrowserFixtureClient("search-resume"),
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    const resume = await screen.findByRole("button", { name: "Resume" });
    resume.focus();
    await user.click(resume);
    const dialog = await screen.findByRole("dialog", {
      name: "Resume in Claude Code?",
    });
    expect(await within(dialog).findByText(/^Folder:/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(document.activeElement).toBe(resume);
  });

  it("shows the session as Markdown and copies all of it", async () => {
    const base = createBrowserFixtureClient("search-resume");
    const text = "# Fix the login test\n\n## User\n\n> It fails.\n";
    const getSessionMarkdown = vi.fn(async () => text);
    const user = userEvent.setup();
    renderWithClient(
      { ...base, getSessionMarkdown },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    const trigger = await screen.findByRole("button", { name: "Export" });
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog", {
      name: "Export as Markdown",
    });
    const shown = await within(dialog).findByRole("textbox", {
      name: "Session as Markdown",
    });
    expect((shown as HTMLTextAreaElement).value).toBe(text);
    expect(getSessionMarkdown).toHaveBeenCalledWith("session-claude-73A9");

    const copy = within(dialog).getByRole("button", { name: "Copy" });
    const writeText = vi
      .spyOn(navigator.clipboard, "writeText")
      .mockRejectedValueOnce(new Error("Denied"));
    await user.click(copy);
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "Could not copy. Select the text and copy it.",
    );
    await user.click(copy);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(writeText).toHaveBeenLastCalledWith(text);
    expect(await navigator.clipboard.readText()).toBe(text);
    expect(document.querySelector(".success-message")?.textContent).toBe(
      "Markdown copied.",
    );
    expect(document.activeElement).toBe(trigger);
  });

  it("shows only the start of a very long export and copies all of it", async () => {
    const text = "word ".repeat(50_000);
    const user = userEvent.setup();
    renderWithClient(
      {
        ...createBrowserFixtureClient("search-resume"),
        getSessionMarkdown: async () => text,
      },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    await user.click(await screen.findByRole("button", { name: "Export" }));
    const shown = await screen.findByRole("textbox", {
      name: "Session as Markdown",
    });
    expect((shown as HTMLTextAreaElement).value.length).toBe(200_000);
    expect(
      screen.getByText("Only the start is shown. Copy takes all of it."),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Copy" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await navigator.clipboard.readText()).toBe(text);
  });

  it("says why a session could not be exported", async () => {
    const base = createBrowserFixtureClient("search-resume");
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        getSessionMarkdown: async () => {
          throw new Error("The secret filter is unavailable.");
        },
      },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    await user.click(await screen.findByRole("button", { name: "Export" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "The secret filter is unavailable.",
    );
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("keeps a failed resume explanation inside the active confirmation and retries once", async () => {
    const base = createBrowserFixtureClient("search-resume");
    let release: ((receipt: ActionReceipt) => void) | undefined;
    const retry = new Promise<ActionReceipt>((resolve) => {
      release = resolve;
    });
    const resumeSession = vi
      .fn(base.resumeSession)
      .mockRejectedValueOnce(
        new Error("Terminal startup failed. Retry resume."),
      )
      .mockImplementationOnce(() => retry);
    const preview = await base.previewResume("session-claude-73A9");
    const command = "claude --resume claude-jev-73A9";
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        resumeSession,
        previewResume: async () => ({
          ...preview,
          commandDescription: command,
          projectDirectory: "/synthetic/project with spaces",
          projectContextKnown: true,
        }),
      },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    const trigger = await screen.findByRole("button", { name: "Resume" });
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog", {
      name: "Resume in Claude Code?",
    });
    await within(dialog).findByText(/^Folder:/);
    await user.click(
      await within(dialog).findByRole("button", {
        name: "Resume",
      }),
    );
    expect((await within(dialog).findByRole("alert")).textContent).toContain(
      "Terminal startup failed. Retry resume.",
    );
    expect(screen.getByRole("status").textContent).toBe("");
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(
      within(dialog).getByText("Folder: /synthetic/project with spaces"),
    ).toBeTruthy();
    expect(within(dialog).queryByText(command)).toBeNull();
    const confirm = within(dialog).getByRole("button", {
      name: "Resume",
    });
    expect((confirm as HTMLButtonElement).disabled).toBe(false);
    act(() => {
      fireEvent.click(confirm);
      fireEvent.click(confirm);
    });
    expect(resumeSession).toHaveBeenCalledTimes(2);
    expect(resumeSession).toHaveBeenNthCalledWith(2, "session-claude-73A9");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    for (const name of ["Opening…", "Cancel", "Close dialog"]) {
      expect(
        (within(dialog).getByRole("button", { name }) as HTMLButtonElement)
          .disabled,
      ).toBe(true);
    }
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBe(dialog);
    const message = "Claude Code opened in a new terminal window.";
    await act(async () => {
      release?.({ ok: true, status: "warning", message });
      await retry;
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(
      screen.getByText(message, { selector: ".success-message p" }),
    ).toBeTruthy();
    expect(document.activeElement).toBe(trigger);
  });

  it.each(["Cancel", "Close dialog", "Escape"])(
    "dismisses a failed resume with %s, restores focus and clears the next preview",
    async (close) => {
      const base = createBrowserFixtureClient("search-resume");
      const resumeSession = vi
        .fn(base.resumeSession)
        .mockRejectedValue(new Error("Terminal startup failed. Retry resume."));
      const user = userEvent.setup();
      renderWithClient(
        { ...base, resumeSession },
        <SessionsPage sessionId="session-claude-73A9" />,
      );
      const trigger = await screen.findByRole("button", { name: "Resume" });
      await user.click(trigger);
      const dialog = await screen.findByRole("dialog");
      await within(dialog).findByText(/^Folder:/);
      await user.click(
        await within(dialog).findByRole("button", {
          name: "Resume",
        }),
      );
      await within(dialog).findByRole("alert");
      if (close === "Escape") await user.keyboard("{Escape}");
      else
        await user.click(within(dialog).getByRole("button", { name: close }));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.activeElement).toBe(trigger);
      expect(screen.queryByRole("alert")).toBeNull();
      await user.click(trigger);
      const next = await screen.findByRole("dialog");
      await within(next).findByText(/^Folder:/);
      expect(within(next).queryByRole("alert")).toBeNull();
      expect(screen.getByRole("status").textContent).toBe("");
      expect(resumeSession).toHaveBeenCalledTimes(1);
    },
  );

  it.each(["unavailable", "cancelled"] as const)(
    "keeps a resolved %s resume receipt inside confirmation without false success",
    async (status) => {
      const base = createBrowserFixtureClient("search-resume");
      const message = "No interactive harness was started.";
      const user = userEvent.setup();
      renderWithClient(
        {
          ...base,
          resumeSession: async () => ({ ok: false, status, message }),
        },
        <SessionsPage sessionId="session-claude-73A9" />,
      );
      await user.click(await screen.findByRole("button", { name: "Resume" }));
      const dialog = await screen.findByRole("dialog");
      await within(dialog).findByText(/^Folder:/);
      await user.click(
        await within(dialog).findByRole("button", {
          name: "Resume",
        }),
      );
      expect((await within(dialog).findByRole("alert")).textContent).toBe(
        message,
      );
      expect(screen.getByRole("status").textContent).toBe("");
      expect(
        (
          within(dialog).getByRole("button", {
            name: "Resume",
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false);
    },
  );

  it("keeps resume preview failures recoverable without running the command", async () => {
    const base = createBrowserFixtureClient("search-resume");
    const previewResume = vi
      .fn(base.previewResume)
      .mockRejectedValueOnce(new Error("Exact native target is unavailable."));
    const resumeSession = vi.fn(base.resumeSession);
    const user = userEvent.setup();
    renderWithClient(
      { ...base, previewResume, resumeSession },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    const trigger = await screen.findByRole("button", { name: "Resume" });
    await user.click(trigger);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Exact native target is unavailable.",
    );
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText(/^Folder:/);
    expect(within(dialog).queryByRole("alert")).toBeNull();
    expect(resumeSession).not.toHaveBeenCalled();
    expect(previewResume).toHaveBeenNthCalledWith(2, "session-claude-73A9");
  });

  it("traps keyboard focus inside destructive confirmation and closes on Escape", async () => {
    const user = userEvent.setup();
    renderWithClient(
      createBrowserFixtureClient("search-resume"),
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    const trigger = await screen.findByRole("button", {
      name: "Delete session",
    });
    trigger.focus();
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog", {
      name: "Delete this session?",
    });
    const cancel = within(dialog).getByRole("button", { name: "Cancel" });
    const confirm = await within(dialog).findByRole("button", {
      name: "Delete everywhere",
    });
    await waitFor(() => {
      expect((confirm as HTMLButtonElement).disabled).toBe(false);
    });
    confirm.focus();
    await user.tab();
    expect(document.activeElement).toBe(
      within(dialog).getByRole("button", { name: "Close dialog" }),
    );
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
    expect(cancel).not.toBe(document.activeElement);
  });

  it("lists the agent's own copy and deletes it only when asked to", async () => {
    const base = createBrowserFixtureClient("search-resume");
    const deleteSession = vi
      .fn(base.deleteSession)
      .mockRejectedValueOnce(new Error("Close the session first."));
    const user = userEvent.setup();
    renderWithClient(
      { ...base, deleteSession },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    await user.click(
      await screen.findByRole("button", { name: "Delete session" }),
    );
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Also kept by Claude Code");
    expect(within(dialog).getByText(/^4 prompts in /)).toBeTruthy();
    const everywhere = within(dialog).getByRole("button", {
      name: "Delete everywhere",
    });
    await user.click(everywhere);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Close the session first.",
    );
    expect(deleteSession.mock.lastCall?.[2]).toBe(true);
    await user.click(
      within(dialog).getByRole("button", { name: "Delete from Cutokyo" }),
    );
    expect(deleteSession.mock.lastCall?.[2]).toBe(false);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("offers no deletion everywhere while the agent has the session open", async () => {
    const base = createBrowserFixtureClient("search-resume");
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        previewSessionDeletion: async (id) => {
          const preview = await base.previewSessionDeletion(id);
          return {
            ...preview,
            agentCopy: { ...preview.agentCopy, blocked: "Close it there." },
          };
        },
      },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    await user.click(
      await screen.findByRole("button", { name: "Delete session" }),
    );
    const everywhere = await screen.findByRole("button", {
      name: "Delete everywhere",
    });
    expect((everywhere as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Close it there.")).toBeTruthy();
  });

  it.each([
    ["Resume", "previewResume", "Cancel"],
    ["Resume", "previewResume", "Close dialog"],
    ["Resume", "previewResume", "Escape"],
    ["Delete session", "previewSessionDeletion", "Cancel"],
    ["Delete session", "previewSessionDeletion", "Close dialog"],
    ["Delete session", "previewSessionDeletion", "Escape"],
    ["Export", "getSessionMarkdown", "Cancel"],
    ["Export", "getSessionMarkdown", "Escape"],
  ] as const)(
    "keeps the %s dialog closed when %s answers after %s",
    async (action, command, close) => {
      const { answers, client } = heldPreviews(
        createBrowserFixtureClient("search-resume"),
        command,
      );
      const user = userEvent.setup();
      renderWithClient(
        client,
        <SessionsPage sessionId="session-claude-73A9" />,
      );
      const trigger = await screen.findByRole("button", { name: action });
      const openAndClose = async (requests: number) => {
        await user.click(trigger);
        const dialog = await screen.findByRole("dialog");
        await waitFor(() => expect(answers).toHaveLength(requests));
        expect(within(dialog).getByText("Checking")).toBeTruthy();
        if (close === "Escape") await user.keyboard("{Escape}");
        else
          await user.click(within(dialog).getByRole("button", { name: close }));
        expect(screen.queryByRole("dialog")).toBeNull();
      };

      await openAndClose(1);
      await act(async () => answers[0]!.resolve());
      expect(screen.queryByRole("dialog")).toBeNull();

      await openAndClose(2);
      await act(async () => answers[1]!.reject(new Error("Too late.")));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(screen.queryByRole("alert")).toBeNull();
      expect(document.activeElement).toBe(trigger);
    },
  );

  it.each([
    ["Resume", "previewResume"],
    ["Delete session", "previewSessionDeletion"],
  ] as const)(
    "shows only the latest answer when %s is reopened while checking",
    async (action, command) => {
      const { answers, client } = heldPreviews(
        createBrowserFixtureClient("search-resume"),
        command,
      );
      const user = userEvent.setup();
      renderWithClient(
        client,
        <SessionsPage sessionId="session-claude-73A9" />,
      );
      const trigger = await screen.findByRole("button", { name: action });
      await user.click(trigger);
      await waitFor(() => expect(answers).toHaveLength(1));
      await user.click(screen.getByRole("button", { name: "Cancel" }));
      await user.click(trigger);
      await waitFor(() => expect(answers).toHaveLength(2));

      await act(async () => answers[0]!.reject(new Error("Too late.")));
      const dialog = screen.getByRole("dialog");
      expect(within(dialog).getByText("Checking")).toBeTruthy();
      expect(screen.queryByRole("alert")).toBeNull();

      await act(async () => answers[1]!.resolve());
      expect(screen.getByRole("dialog")).toBe(dialog);
      expect(within(dialog).queryByText("Checking")).toBeNull();
    },
  );

  it.each(["Delete from Cutokyo", "Delete everywhere"])(
    "keeps the dialog open until %s finishes",
    async (action) => {
      const base = createBrowserFixtureClient("search-resume");
      const deletion = deferred();
      const user = userEvent.setup();
      renderWithClient(
        {
          ...base,
          deleteSession: async (...request) => {
            await deletion.promise;
            return base.deleteSession(...request);
          },
        },
        <SessionsPage sessionId="session-claude-73A9" />,
      );
      await user.click(
        await screen.findByRole("button", { name: "Delete session" }),
      );
      const dialog = await screen.findByRole("dialog");
      // "Delete from Cutokyo" is there, disabled, before the check is over.
      await within(dialog).findByText("Also kept by Claude Code");
      await user.click(within(dialog).getByRole("button", { name: action }));
      expect(
        within(dialog).getByRole("button", { name: "Deleting…" }),
      ).toBeTruthy();
      await user.keyboard("{Escape}");
      expect(screen.queryByRole("dialog")).toBe(dialog);
      for (const name of ["Cancel", "Close dialog"]) {
        expect(
          (within(dialog).getByRole("button", { name }) as HTMLButtonElement)
            .disabled,
        ).toBe(true);
      }
      await act(async () => deletion.resolve());
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    },
  );

  it("can be cancelled after a failed deletion, which leaves no error behind", async () => {
    const base = createBrowserFixtureClient("search-resume");
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        deleteSession: async () => {
          throw new Error("Close the session first.");
        },
      },
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    await user.click(
      await screen.findByRole("button", { name: "Delete session" }),
    );
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Also kept by Claude Code");
    await user.click(
      within(dialog).getByRole("button", { name: "Delete from Cutokyo" }),
    );
    await within(dialog).findByRole("alert");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("previews and cancels capture without applying native changes", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const apply = vi.fn(base.applyCaptureSetup);
    const user = userEvent.setup();
    renderWithClient(
      { ...base, applyCaptureSetup: apply },
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    await user.click(
      await screen.findByRole("button", {
        name: "More actions for Claude Code",
      }),
    );
    await user.click(
      screen.getByRole("menuitem", { name: "Install Claude Code" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Install Claude Code?",
    });
    expect(within(dialog).getByLabelText("Files that change")).toBeTruthy();
    expect(apply).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(apply).not.toHaveBeenCalled();
    expect((await base.getBootstrap()).onboardingComplete).toBe(false);
  });

  it("shows a changed file unaltered and lets it wrap only between folders", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const targets = [
      "/Users/me/my-lab (old)/.config/hooks.json (owned hook entries only)",
      String.raw`C:\Users\me\hooks.json (owned hook entries only)`,
    ];
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        previewCaptureSetup: async (...request) => ({
          ...(await base.previewCaptureSetup(...request)),
          targets,
        }),
      },
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    await user.click(
      await screen.findByRole("button", {
        name: "More actions for Claude Code",
      }),
    );
    await user.click(
      screen.getByRole("menuitem", { name: "Install Claude Code" }),
    );
    const files = within(
      await screen.findByLabelText("Files that change"),
    ).getAllByRole("listitem");
    expect(files.map((file) => file.textContent)).toEqual(targets);
    expect(
      files.map((file) =>
        [...file.querySelectorAll(".path-name")].map(
          (name) => name.textContent,
        ),
      ),
    ).toEqual([
      ["/", "Users/", "me/", "my-lab (old)/", ".config/", "hooks.json"],
      ["C:\\", "Users\\", "me\\", "hooks.json"],
    ]);
  });

  it("confirms one pending setup token once and only continues after verified capture", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    let release: (() => void) | undefined;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    const apply = vi.fn(async (token: string) => {
      await pending;
      return base.applyCaptureSetup(token);
    });
    const complete = vi.fn(base.completeOnboarding);
    const user = userEvent.setup();
    renderWithClient(
      { ...base, applyCaptureSetup: apply, completeOnboarding: complete },
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    await user.click(
      await screen.findByRole("checkbox", { name: /stored unencrypted/ }),
    );
    await user.click(
      screen.getByRole("checkbox", { name: "Capture Claude Code" }),
    );
    expect(screen.queryByRole("button", { name: "Continue" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Install selected" }));
    const confirm = await screen.findByRole("button", { name: "Confirm" });
    act(() => {
      fireEvent.click(confirm);
      fireEvent.click(confirm);
    });
    expect(apply).toHaveBeenCalledTimes(1);
    expect(complete).not.toHaveBeenCalled();
    await act(async () => {
      release?.();
      await pending;
    });
    const next = await screen.findByRole("button", { name: "Continue" });
    await waitFor(() =>
      expect((next as HTMLButtonElement).disabled).toBe(false),
    );
    await user.click(next);
    await waitFor(() => {
      expect(complete).toHaveBeenCalledTimes(1);
    });
    expect(complete).toHaveBeenCalledWith({
      mode: "install",
      harnesses: ["claude_code"],
      acknowledgedPlaintextStorage: true,
      proxyEnabled: false,
      analysisEgressEnabled: false,
    });
  });

  it("shows what an agent still needs after its capture is installed", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const known = "A previous install did not finish.";
    const approve = "Codex has not trusted Cutokyo's hooks yet.";
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        previewCaptureSetup: async (harness, operation) => ({
          ...(await base.previewCaptureSetup(harness, operation)),
          issues: [known],
        }),
        applyCaptureSetup: async (token) => {
          const receipt = await base.applyCaptureSetup(token);
          return receipt.harness === "codex"
            ? { ...receipt, issues: [known, approve] }
            : { ...receipt, issues: ["one entry was retained"] };
        },
      },
      <OnboardingPage mode="management" onComplete={() => undefined} />,
    );
    const install = async (name: string) => {
      await user.click(
        await screen.findByRole("button", { name: `More actions for ${name}` }),
      );
      await user.click(
        screen.getByRole("menuitem", { name: `Install ${name}` }),
      );
    };
    const alerts = () =>
      screen.queryAllByRole("alert").map((item) => item.textContent);

    await install("Codex");
    await user.click(await screen.findByRole("button", { name: "Confirm" }));
    // The preview already told the first one, and the change settled it.
    await waitFor(() => expect(alerts()).toEqual([approve]));
    await install("OpenCode");
    await user.click(await screen.findByRole("button", { name: "Confirm" }));
    await waitFor(() =>
      expect(alerts()).toEqual([approve, "OpenCode: one entry was retained"]),
    );
    await install("Codex");
    await screen.findByRole("dialog", { name: "Install Codex?" });
    expect(alerts()).toEqual(["OpenCode: one entry was retained"]);
  });

  it("says why a repair changes nothing instead of opening an empty dialog", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const nothing = "Capture already works; nothing to repair";
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        previewCaptureSetup: async (harness, operation) => ({
          ...(await base.previewCaptureSetup(harness, operation)),
          targets: [],
          actions: [nothing],
        }),
      },
      <OnboardingPage mode="management" onComplete={() => undefined} />,
    );
    await user.click(
      await screen.findByRole("button", { name: "More actions for Codex" }),
    );
    await user.click(screen.getByRole("menuitem", { name: "Repair Codex" }));
    const dialog = await screen.findByRole("dialog", { name: "Repair Codex?" });
    expect(within(dialog).getByText(nothing)).toBeTruthy();
  });

  it("marks each agent Ready only after its configuration is verified", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const user = userEvent.setup();
    renderWithClient(
      base,
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    await user.click(
      await screen.findByRole("checkbox", { name: /stored unencrypted/ }),
    );
    for (const name of ["Claude Code", "Codex", "OpenCode"]) {
      const row = screen.getByRole("listitem", { name: `${name} capture` });
      expect(within(row).queryByText("Ready")).toBeNull();
      await user.click(within(row).getByRole("checkbox"));
    }
    await user.click(screen.getByRole("button", { name: "Install selected" }));
    for (const name of ["Claude Code", "Codex", "OpenCode"]) {
      await user.click(await screen.findByRole("button", { name: "Confirm" }));
      await waitFor(() =>
        expect(
          within(
            screen.getByRole("listitem", { name: `${name} capture` }),
          ).getByText("Ready"),
        ).toBeTruthy(),
      );
    }
    expect(
      await screen.findByRole("button", { name: "Continue" }),
    ).toBeTruthy();
  });

  it("keeps unavailable recovery inline and permits an explicit retry", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const preview = vi
      .fn(base.previewCaptureSetup)
      .mockRejectedValueOnce(
        new Error("Native harness missing. Install it, then restart Cutokyo."),
      );
    const user = userEvent.setup();
    renderWithClient(
      { ...base, previewCaptureSetup: preview },
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    const repair = async () => {
      await user.click(
        await screen.findByRole("button", { name: "More actions for Codex" }),
      );
      await user.click(screen.getByRole("menuitem", { name: "Repair Codex" }));
    };
    await repair();
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Native harness missing",
    );
    await repair();
    expect(await screen.findByRole("dialog")).toBeTruthy();
    expect(preview).toHaveBeenNthCalledWith(2, "codex", "recover");
  });

  it("lets the person go on when a chosen agent is not installed", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        previewCaptureSetup: async () => {
          throw new Error("OpenCode is not installed.");
        },
      },
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    const openCode = await screen.findByRole<HTMLInputElement>("checkbox", {
      name: "Capture OpenCode",
    });
    await user.click(openCode);
    await user.click(screen.getByRole("checkbox", { name: /unencrypted/ }));
    await user.click(screen.getByRole("button", { name: "Install selected" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "OpenCode is not installed.",
    );
    expect(openCode.checked).toBe(false);
    expect(screen.getByRole("button", { name: "Skip for now" })).toBeTruthy();
  });

  it("says which agent is being checked until its plan is ready", async () => {
    const base = createBrowserFixtureClient("onboarding-empty");
    let finish: () => void = () => undefined;
    const started = new Promise<void>((resolve) => {
      finish = resolve;
    });
    const user = userEvent.setup();
    renderWithClient(
      {
        ...base,
        previewCaptureSetup: async (harness, operation) => {
          await started;
          return base.previewCaptureSetup(harness, operation);
        },
      },
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    await user.click(
      await screen.findByRole("button", { name: "More actions for Codex" }),
    );
    await user.click(screen.getByRole("menuitem", { name: "Install Codex" }));
    const row = screen.getByRole("listitem", { name: "Codex capture" });
    expect(within(row).getByText("Checking…")).toBeTruthy();
    finish();
    expect(await screen.findByRole("dialog")).toBeTruthy();
    expect(within(row).queryByText("Checking…")).toBeNull();
  });

  it("requires the storage acknowledgement before skipping, and keeps optional egress off", async () => {
    const client = createBrowserFixtureClient("onboarding-empty");
    const user = userEvent.setup();
    renderWithClient(
      client,
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    const skip = await screen.findByRole("button", { name: "Skip for now" });
    const acknowledgement = screen.getByRole("checkbox", {
      name: /stored unencrypted/,
    });
    // An unacknowledged click says why it did nothing instead of looking dead.
    await user.click(skip);
    expect((await screen.findByRole("alert")).textContent).toContain(
      "History is stored unencrypted on this device",
    );
    expect(document.activeElement).toBe(acknowledgement);
    expect(acknowledgement.getAttribute("aria-invalid")).toBe("true");
    expect((await client.getBootstrap()).onboardingComplete).toBe(false);
    await user.click(acknowledgement);
    expect(screen.queryByRole("alert")).toBeNull();
    await user.click(skip);
    await waitFor(async () => {
      expect((await client.getBootstrap()).onboardingComplete).toBe(true);
    });
    expect((await client.getProxyStatus()).proxyEnabled).toBe(false);
  });

  it("does not call history unencrypted when a terminal encrypted it first", async () => {
    const client = createBrowserFixtureClient("onboarding-empty");
    await client.turnOnEncryption("correct horse");
    const user = userEvent.setup();
    renderWithClient(
      client,
      <OnboardingPage mode="onboarding" onComplete={() => undefined} />,
    );
    const skip = await screen.findByRole("button", { name: "Skip for now" });
    await waitFor(() =>
      expect(screen.queryByText(/stored unencrypted/)).toBeNull(),
    );
    await user.click(skip);
    await waitFor(async () => {
      expect((await client.getBootstrap()).onboardingComplete).toBe(true);
    });
  });

  it("offers a retry for command-boundary errors", async () => {
    const base = createBrowserFixtureClient("populated-dashboard");
    const client: CommandClient = {
      ...base,
      getDashboard: async () => {
        throw new Error("Synthetic dashboard failure");
      },
    };
    renderWithClient(client, <DashboardPage />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Synthetic dashboard failure");
    expect(screen.getByText("Synthetic dashboard failure")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  });

  it("keeps coverage as plain text inside session details, not a badge", async () => {
    renderWithClient(
      createBrowserFixtureClient("search-resume"),
      <SessionsPage sessionId="session-claude-73A9" />,
    );
    await screen.findByRole("heading", { name: "Timeline" });
    expect(screen.getAllByText("Coverage").length).toBeGreaterThan(0);
    expect(document.querySelector(".status-pill--complete")).toBeNull();
  });
});
