import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CommandProvider } from "../commands/context.js";
import { AnnouncementProvider } from "../components/Announcer.js";
import type {
  CommandClient,
  SessionFilters,
  SessionSearchResponse,
} from "../contracts.js";
import { DEFAULT_SESSION_FILTERS } from "../domain/sessionSearch.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import { dashboardSessions } from "../fixtures/scenarios.js";
import { SessionsPage } from "./SessionsPage.js";

function response(filters: SessionFilters): SessionSearchResponse {
  return {
    meta: {
      freshness: "complete",
      notices: [],
      generatedAt: "2026-10-04T12:00:00Z",
    },
    sessions: [
      {
        ...dashboardSessions[0]!,
        matches:
          filters.text === ""
            ? []
            : [
                {
                  source: "transcript",
                  text: "needle <script>alert('unsafe')</script> café",
                  terms: ["needle", "cafe"],
                },
              ],
      },
    ],
    total: 101,
    offset: filters.offset,
    limit: filters.limit,
    hasMore: filters.offset + filters.limit < 101,
    availableProjects: ["cutokyo-community"],
    availableBranches: ["feature/observability"],
    availableTools: ["Read"],
    availableSkills: ["cutokyo-contract"],
    availableAgents: ["desktop-builder"],
  };
}

function setup(
  search = vi.fn(async (filters: SessionFilters) => response(filters)),
) {
  const client: CommandClient = {
    ...createBrowserFixtureClient("search-resume"),
    searchSessions: search,
  };
  const tree = (id: string | null) => (
    <CommandProvider client={client}>
      <AnnouncementProvider>
        <SessionsPage sessionId={id} />
      </AnnouncementProvider>
    </CommandProvider>
  );
  const view = render(tree(null));
  return { search, tree, view };
}

beforeEach(() => {
  sessionStorage.clear();
});
afterEach(() => {
  vi.useRealTimers();
});

async function settle() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(250);
  });
}

describe("session search", () => {
  it("shows every active additional constraint while More filters is collapsed", async () => {
    const active = {
      project: "cutokyo-community",
      branch: "feature/observability",
      tool: "Read",
      skill: "cutokyo-contract",
      agent: "desktop-builder",
    };
    sessionStorage.setItem(
      `cutokyo.session-search:${location.search}`,
      JSON.stringify({ ...DEFAULT_SESSION_FILTERS, ...active }),
    );
    const { search } = setup();
    await screen.findByText("101 sessions");
    const summary = screen.getByLabelText("Active additional filters");
    expect(summary.closest("details")?.hasAttribute("open")).toBe(false);
    for (const [field, value] of Object.entries(active)) {
      expect(summary.textContent).toContain(
        `${field[0]!.toUpperCase()}${field.slice(1)}: ${value}`,
      );
    }
    expect(search.mock.lastCall?.[0]).toMatchObject(active);
    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    await waitFor(() =>
      expect(screen.queryByLabelText("Active additional filters")).toBeNull(),
    );
  });

  it("offers every app a session can be opened in", async () => {
    setup();
    const filter = await screen.findByRole("combobox", { name: "Opened in" });
    expect(
      within(filter)
        .getAllByRole("option")
        .map((option) => option.textContent),
    ).toEqual(["Any app", "Terminal", "T3 Code", "Claude desktop app"]);
  });

  it("names the app a session was opened in and filters by it", async () => {
    const { search } = setup();
    const row = (
      await screen.findByRole("link", { name: "Reconcile usage capture" })
    ).closest("article");
    expect(row?.textContent).toContain("T3 Code");
    fireEvent.change(screen.getByRole("combobox", { name: "Opened in" }), {
      target: { value: "t3_code" },
    });
    await waitFor(() =>
      expect(search.mock.lastCall?.[0]).toMatchObject({ openedIn: "t3_code" }),
    );
    expect(screen.getByRole("button", { name: "Clear filters" })).toBeTruthy();
  });

  it("offers Clear filters for a filter, never for the page alone", async () => {
    const { search } = setup();
    const nextPage = () =>
      screen.getByRole("button", { name: "Next page" }) as HTMLButtonElement;
    const clearFilters = () =>
      screen.queryByRole("button", { name: "Clear filters" });
    await screen.findByText("1–1 of 101");
    expect(clearFilters()).toBeNull();

    fireEvent.click(nextPage());
    await screen.findByText("51–51 of 101");
    expect(clearFilters()).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Claude Code" }));
    await screen.findByText("1–1 of 101");
    expect(clearFilters()).not.toBeNull();
    await waitFor(() => expect(nextPage().disabled).toBe(false));
    fireEvent.click(nextPage());
    await screen.findByText("51–51 of 101");
    expect(search.mock.lastCall?.[0]).toMatchObject({
      harness: "claude_code",
      offset: 50,
    });
    expect(clearFilters()).not.toBeNull();
  });

  it("debounces typing and labels retained results while the query is pending", async () => {
    vi.useFakeTimers();
    const { search } = setup();
    await act(async () => {});
    const field = screen.getByRole("searchbox", {
      name: "Search session content",
    });
    fireEvent.change(field, { target: { value: "needle" } });
    fireEvent.change(field, { target: { value: "needle migration" } });
    expect(search).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/Showing previous results/)).toBeTruthy();
    expect(
      screen.getByRole("link", { name: "Reconcile usage capture" }),
    ).toBeTruthy();
    await settle();
    expect(search).toHaveBeenCalledTimes(2);
    expect(search.mock.calls[1]?.[0].text).toBe("needle migration");
    expect(screen.queryByText(/Showing previous results/)).toBeNull();
  });

  it("keeps stale rows and query on errors, shows the error, and retries the current request", async () => {
    vi.useFakeTimers();
    const search = vi.fn(async (filters: SessionFilters) => response(filters));
    setup(search);
    await act(async () => {});
    search.mockRejectedValueOnce(new Error("SQLite index unavailable"));
    fireEvent.change(screen.getByRole("searchbox"), {
      target: { value: "needle" },
    });
    await settle();
    expect(screen.getByText("SQLite index unavailable")).toBeTruthy();
    expect(screen.getByText(/not for the current search/)).toBeTruthy();
    expect(
      screen.getByRole("link", { name: "Reconcile usage capture" }),
    ).toBeTruthy();
    expect((screen.getByRole("searchbox") as HTMLInputElement).value).toBe(
      "needle",
    );
    fireEvent.click(screen.getByRole("button", { name: /Retry/ }));
    await act(async () => {});
    expect(search.mock.lastCall?.[0].text).toBe("needle");
    expect(screen.queryByText("SQLite index unavailable")).toBeNull();
  });

  it("renders bounded match text as React text with safe Unicode-aware highlights", async () => {
    sessionStorage.setItem(
      `cutokyo.session-search:${location.search}`,
      JSON.stringify({ ...DEFAULT_SESSION_FILTERS, text: "needle cafe" }),
    );
    setup();
    await screen.findByText(/alert\('unsafe'\)/);
    expect(document.querySelector(".session-matches script")).toBeNull();
    expect(
      [...document.querySelectorAll(".session-matches mark")].map(
        (node) => node.textContent,
      ),
    ).toEqual(["needle", "café"]);
    expect(screen.getByText("transcript")).toBeTruthy();
  });

  it("shows newest order without words to rank and restores the chosen sort when searching", async () => {
    const { search } = setup();
    await screen.findByText("101 sessions");
    const sort = screen.getByLabelText("Sort") as HTMLSelectElement;
    const field = screen.getByRole("searchbox", {
      name: "Search session content",
    });
    const expectNewestOnly = () => {
      expect(sort.disabled).toBe(true);
      expect(sort.value).toBe("newest");
      const hint = document.getElementById(
        sort.getAttribute("aria-describedby") ?? "",
      );
      expect(hint?.textContent).toBe(
        "Relevance ranking applies when you search",
      );
    };
    expectNewestOnly();

    fireEvent.change(field, { target: { value: "-- ::" } });
    await waitFor(() => expect(search.mock.lastCall?.[0].text).toBe("-- ::"));
    expectNewestOnly();

    fireEvent.change(field, { target: { value: "needle" } });
    await waitFor(() => expect(sort.disabled).toBe(false));
    expect(sort.value).toBe("relevance");
    expect(sort.hasAttribute("aria-describedby")).toBe(false);
    expect(
      screen.queryByText("Relevance ranking applies when you search"),
    ).toBeNull();
    await waitFor(() =>
      expect(search.mock.lastCall?.[0]).toMatchObject({
        text: "needle",
        sort: "relevance",
      }),
    );

    fireEvent.change(sort, { target: { value: "newest" } });
    fireEvent.change(field, { target: { value: "" } });
    await waitFor(() => expect(sort.disabled).toBe(true));
    expectNewestOnly();
    fireEvent.change(field, { target: { value: "needle" } });
    await waitFor(() => expect(sort.disabled).toBe(false));
    expect(sort.value).toBe("newest");

    fireEvent.change(sort, { target: { value: "relevance" } });
    fireEvent.change(field, { target: { value: " " } });
    await waitFor(() => expect(sort.disabled).toBe(true));
    expectNewestOnly();
    fireEvent.change(field, { target: { value: "migration" } });
    await waitFor(() => expect(sort.disabled).toBe(false));
    expect(sort.value).toBe("relevance");
    await waitFor(() =>
      expect(search.mock.lastCall?.[0]).toMatchObject({
        text: "migration",
        sort: "relevance",
      }),
    );
  });

  it("opens each page of results at its first row", async () => {
    const { view } = setup();
    // The app shell owns the scroll area around the page.
    view.container.id = "main-content";
    await screen.findByText("1–1 of 101");
    for (const [button, shown] of [
      ["Next page", "51–51 of 101"],
      ["Previous page", "1–1 of 101"],
    ] as const) {
      view.container.scrollTop = 900;
      fireEvent.click(screen.getByRole("button", { name: button }));
      expect(await screen.findByText(shown)).toBeTruthy();
      expect(view.container.scrollTop).toBe(0);
    }
  });

  it("restores query, filters, sort and page after the exact detail/back link", async () => {
    const { view, tree, search } = setup();
    await screen.findByText("101 sessions");
    fireEvent.change(screen.getByRole("searchbox"), {
      target: { value: "needle" },
    });
    await waitFor(() => expect(search.mock.lastCall?.[0].text).toBe("needle"));
    fireEvent.click(screen.getByRole("button", { name: "Claude Code" }));
    fireEvent.change(screen.getByLabelText("Sort"), {
      target: { value: "newest" },
    });
    fireEvent.change(screen.getByLabelText("Tool"), {
      target: { value: "Read" },
    });
    await waitFor(() => expect(search.mock.lastCall?.[0].tool).toBe("Read"));
    await waitFor(() =>
      expect(
        (screen.getByRole("button", { name: "Next page" }) as HTMLButtonElement)
          .disabled,
      ).toBe(false),
    );
    fireEvent.click(screen.getByRole("button", { name: "Next page" }));
    await waitFor(() => expect(search.mock.lastCall?.[0].offset).toBe(50));
    const link = screen.getByRole("link", { name: "Reconcile usage capture" });
    expect(link.getAttribute("href")).toBe("#/sessions/session-claude-73A9");
    fireEvent.click(link);
    view.rerender(tree("session-claude-73A9"));
    const back = await screen.findByRole("link", { name: "Back to sessions" });
    expect(back.getAttribute("href")).toBe("#/sessions");
    fireEvent.click(back);
    view.rerender(tree(null));
    await waitFor(() =>
      expect(search.mock.lastCall?.[0]).toMatchObject({
        text: "needle",
        harness: "claude_code",
        sort: "newest",
        tool: "Read",
        offset: 50,
      }),
    );
    expect((screen.getByRole("searchbox") as HTMLInputElement).value).toBe(
      "needle",
    );
    expect((screen.getByLabelText("Tool") as HTMLSelectElement).value).toBe(
      "Read",
    );
    expect(
      screen
        .getByRole("button", { name: "Claude Code" })
        .getAttribute("aria-pressed"),
    ).toBe("true");
  });

  it("offers clear recovery for no matches even if stored history has no project", async () => {
    const empty = vi.fn(async (filters: SessionFilters) => ({
      ...response(filters),
      sessions: [],
      total: 0,
      hasMore: false,
      availableProjects: [],
    }));
    sessionStorage.setItem(
      `cutokyo.session-search:${location.search}`,
      JSON.stringify({ ...DEFAULT_SESSION_FILTERS, text: "missing" }),
    );
    setup(empty);
    expect(
      await screen.findByText("No sessions match these filters"),
    ).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Clear search and filters" }),
    );
    await waitFor(() => expect(empty.mock.lastCall?.[0].text).toBe(""));
    expect(await screen.findByText("No sessions yet")).toBeTruthy();
  });
});
