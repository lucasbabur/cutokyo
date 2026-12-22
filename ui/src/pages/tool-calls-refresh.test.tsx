import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CommandProvider } from "../commands/context.js";
import type { CommandClient, ToolCallSample } from "../contracts.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import { MetricsPage } from "./MetricsPage.js";

const call = (name: string): ToolCallSample => ({
  id: `call:${name}`,
  sessionId: "session-claude-73A9",
  sessionTitle: "Reconcile usage capture",
  harness: "claude_code",
  state: "succeeded",
  startedAt: "2026-09-19T16:42:00Z",
  endedAt: null,
  input: { command: name },
  output: "ok",
});

/** A history of Bash calls, newest first, that can grow while the page is open. */
function growingHistory(size: number) {
  const fixture = createBrowserFixtureClient(null);
  let calls = Array.from({ length: size }, (_, index) => call(`old ${index}`));
  const getToolCallSamples = vi.fn<CommandClient["getToolCallSamples"]>(
    async ({ offset, limit }) => ({
      total: calls.length,
      offset,
      limit,
      hasMore: offset + limit < calls.length,
      samples: calls.slice(offset, offset + limit),
    }),
  );
  const client: CommandClient = {
    ...fixture,
    getToolCallSamples,
    getToolCallStats: async (filters) => {
      const stats = await fixture.getToolCallStats(filters);
      return {
        ...stats,
        tools: stats.tools.map((tool) =>
          tool.toolName === "Bash"
            ? {
                ...tool,
                total: calls.length,
                succeeded: calls.length,
                failed: 0,
              }
            : tool,
        ),
      };
    },
  };
  return {
    client,
    getToolCallSamples,
    names: () =>
      calls.map((sample) => (sample.input as { command: string }).command),
    /** Stores newer calls; the page hears about them only from `announce`. */
    store: (count: number) => {
      const before = calls.length;
      calls = [
        ...Array.from({ length: count }, (_, index) =>
          call(`new ${before + count - index}`),
        ),
        ...calls,
      ];
    },
    announce: () => act(() => fixture.emitHistoryImported()),
  };
}

function show(client: CommandClient) {
  return render(
    <CommandProvider client={client}>
      <MetricsPage toolName="Bash" />
    </CommandProvider>,
  );
}

const listed = () =>
  screen
    .getAllByRole("listitem")
    .map((item) => item.querySelector("code")?.textContent);
const loadMore = (count: number) =>
  screen.findByRole("button", { name: `Load ${count} more` });
const heading = (name: string) => screen.findByRole("heading", { name });

let errors: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  errors = vi.spyOn(console, "error").mockImplementation(() => undefined);
  sessionStorage.setItem(
    "cutokyo.metrics-filters",
    JSON.stringify({ harness: "all", dateRange: "all" }),
  );
});
afterEach(() => {
  errors.mockRestore();
  sessionStorage.clear();
});

describe("a tool's calls while history is imported", () => {
  it("lists every call once when new ones arrive between two pages", async () => {
    const history = growingHistory(60);
    show(history.client);
    await heading("60 calls, newest first");
    history.store(3);
    await userEvent.click(await loadMore(25));
    await waitFor(() => expect(listed()).toHaveLength(50));
    expect(listed()).toEqual(history.names().slice(0, 50));
    await heading("63 calls, newest first");
    await userEvent.click(await loadMore(13));
    await waitFor(() => expect(listed()).toEqual(history.names()));
    expect(screen.queryByRole("button", { name: /more$/ })).toBeNull();
    // React reports repeated keys here.
    expect(errors).not.toHaveBeenCalled();
  });

  it("shows new calls when an import finishes, keeping what was loaded", async () => {
    const history = growingHistory(60);
    show(history.client);
    await userEvent.click(await loadMore(25));
    await waitFor(() => expect(listed()).toHaveLength(50));
    const open = screen.getAllByRole("listitem")[30]!;
    await userEvent.click(within(open).getByText("old 30"));
    history.store(2);
    history.announce();
    await heading("62 calls, newest first");
    expect(listed()).toEqual(history.names().slice(0, 50));
    expect(await loadMore(12)).toBeTruthy();
    expect(open.isConnected).toBe(true);
    expect(open.querySelector("details")?.open).toBe(true);
  });

  it("shows a new call after every older one was loaded", async () => {
    const history = growingHistory(30);
    show(history.client);
    await userEvent.click(await loadMore(5));
    await waitFor(() => expect(listed()).toHaveLength(30));
    history.store(1);
    history.announce();
    await heading("31 calls, newest first");
    expect(listed()).toEqual(history.names());
    expect(screen.queryByRole("button", { name: /more$/ })).toBeNull();
  });

  it("lists a call once when it moves between two reads of one page", async () => {
    const history = growingHistory(90);
    show(history.client);
    await userEvent.click(await loadMore(25));
    await waitFor(() => expect(listed()).toHaveLength(50));
    const read = history.getToolCallSamples.getMockImplementation()!;
    history.getToolCallSamples.mockImplementationOnce(async (request) => {
      const page = await read(request);
      history.store(2);
      return page;
    });
    await userEvent.click(await loadMore(25));
    await waitFor(() => expect(listed().length).toBeGreaterThanOrEqual(75));
    expect(new Set(listed()).size).toBe(listed().length);
    expect(errors).not.toHaveBeenCalled();
  });

  it("keeps the calls on screen when a page fails, and Retry adds it", async () => {
    const history = growingHistory(60);
    show(history.client);
    const more = await loadMore(25);
    history.getToolCallSamples.mockRejectedValueOnce(new Error("busy"));
    await userEvent.click(more);
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(/busy/)).toBeTruthy();
    expect(listed()).toHaveLength(25);
    await userEvent.click(screen.getByRole("button", { name: /retry|again/i }));
    await waitFor(() => expect(listed()).toEqual(history.names().slice(0, 50)));
  });
});
