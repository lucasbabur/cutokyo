import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CommandProvider } from "../commands/context.js";
import type { CommandClient } from "../contracts.js";
import { createBrowserFixtureClient } from "../fixtures/browserAdapter.js";
import { MetricsPage, durationText } from "./MetricsPage.js";

function show(client: CommandClient) {
  return render(
    <CommandProvider client={client}>
      <MetricsPage toolName={null} />
    </CommandProvider>,
  );
}

const card = (title: string) => {
  const label = screen.getByText(title);
  const article = label.closest("article");
  if (article === null) throw new Error(`no card for ${title}`);
  return within(article);
};

afterEach(() => sessionStorage.clear());

describe("metrics", () => {
  it("shows headline metrics for the last 7 days against the week before", async () => {
    const client = createBrowserFixtureClient(null);
    const metrics = vi.spyOn(client, "getSetupMetrics");
    show(client);
    await screen.findByRole("heading", { name: "By harness" });
    expect(metrics).toHaveBeenLastCalledWith(
      expect.objectContaining({ dateRange: "7d", harness: "all" }),
    );
    // (156 + 41) failed of (5533 + 412) finished.
    expect(card("Tool error rate").getByText("3.3%")).toBeTruthy();
    // Only Claude records interrupts: 12 of 383 messages, before 19 of 410.
    expect(card("Interrupts per 100 messages").getByText("3.1")).toBeTruthy();
    expect(
      card("Interrupts per 100 messages").getByText("Previous: 4.6"),
    ).toBeTruthy();
    expect(card("Corrections per 100 messages").getByText("2.9")).toBeTruthy();
    expect(card("Cache hit rate").getByText("99.1%")).toBeTruthy();
    expect(card("Compactions per session").getByText("0.43")).toBeTruthy();
    const autonomy = card("Autonomy span");
    expect(autonomy.getByText("28s")).toBeTruthy();
    expect(autonomy.getByText("3m 14s")).toBeTruthy();
  });

  it("splits turn time by what agents waited for and ranks slow programs", async () => {
    show(createBrowserFixtureClient(null));
    const turns = await screen.findByRole("region", {
      name: "Turn time · 67h 30m",
    });
    // Codex has no turn times here, so only Claude counts: 58,320s of 243,000s.
    const commands = within(turns).getByRole("row", { name: /^Commands/ });
    expect(within(commands).getByText("16h 12m")).toBeTruthy();
    expect(within(commands).getByText("24.0%")).toBeTruthy();
    expect(within(commands).getByText("20.0%")).toBeTruthy();
    const model = within(turns).getByRole("row", { name: /^Model/ });
    expect(within(model).getByText("28.0%")).toBeTruthy();
    const programs = screen.getByRole("region", { name: "Slowest programs" });
    const cargo = within(programs).getByRole("row", { name: /cargo/ });
    expect(within(cargo).getByText("6h")).toBeTruthy();
    expect(within(cargo).getByText("8m 18s")).toBeTruthy();
  });

  it("shows waits for the person, repeated reads and project cost at list price", async () => {
    show(createBrowserFixtureClient(null));
    const waits = await screen.findByRole("region", {
      name: "Waiting for you",
    });
    const claude = within(waits).getByRole("row", { name: /Claude Code/ });
    expect(within(claude).getByText("2m 24s")).toBeTruthy();
    expect(within(claude).getByText("21h 45m")).toBeTruthy();
    expect(within(claude).getByText("21")).toBeTruthy();
    // 206 of 1210 reads, before 200 of 1000; Codex has no read tool.
    const harnesses = screen.getByRole("region", { name: "By harness" });
    expect(within(harnesses).getByText("17.0%")).toBeTruthy();
    expect(within(harnesses).getByText("20.0%")).toBeTruthy();
    const projects = screen.getByRole("region", { name: "Projects" });
    const ours = within(projects).getByRole("row", { name: /cutokyo/ });
    // 922,166 plain input, 1.08B cache reads, 27M cache writes, 2.1M output.
    expect(within(ours).getByText("$396.79")).toBeTruthy();
    expect(within(ours).getByText("56h")).toBeTruthy();
    expect(within(ours).getByText("17h")).toBeTruthy();
    const ephra = within(projects).getByRole("row", { name: /^ephra/ });
    expect(within(ephra).getByText(/^≥ \$/)).toBeTruthy();
    const none = within(projects).getByRole("row", { name: /No project/ });
    expect(within(none).getAllByText("—")).toHaveLength(2);
  });

  it("links repeat failures to their tool samples and lists unused items", async () => {
    show(createBrowserFixtureClient(null));
    const failures = await screen.findByRole("region", {
      name: "Repeat failures",
    });
    expect(
      within(failures)
        .getByRole("link", { name: "herdr-progress" })
        .getAttribute("href"),
    ).toBe("#/metrics/Bash");
    const servers = screen.getByRole("region", { name: "MCP servers" });
    const ephra = within(servers).getByRole("row", { name: /ephra-tools/ });
    expect(within(ephra).getByText("14.1%")).toBeTruthy();
    expect(within(ephra).getByText("3 failed since")).toBeTruthy();
    expect(
      screen.getByRole("region", { name: /^Unused skills · \d+$/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("region", { name: "Projects" }).textContent,
    ).toContain("No project");
  });

  it("tells nothing installed apart from everything used", async () => {
    const client = createBrowserFixtureClient(null);
    const metrics = client.getSetupMetrics.bind(client);
    show({
      ...client,
      getSetupMetrics: async (filters) => ({
        ...(await metrics(filters)),
        unusedSkills: [],
        installedSkills: 0,
        unusedMcpServers: [],
        installedMcpServers: 2,
      }),
    });
    const skills = await screen.findByRole("region", {
      name: /^Unused skills/,
    });
    expect(within(skills).getByText("Nothing installed")).toBeTruthy();
    expect(within(skills).queryByText("Everything was used")).toBeNull();
    const servers = screen.getByRole("region", { name: /^Unused MCP servers/ });
    expect(within(servers).getByText("Everything was used")).toBeTruthy();
  });

  it("keeps unknown harness facts unknown and drops the comparison for any time", async () => {
    show(createBrowserFixtureClient(null));
    await screen.findByRole("heading", { name: "By harness" });
    await userEvent.click(screen.getByRole("button", { name: /Codex/ }));
    expect(
      await card("Interrupts per 100 messages").findByText("—"),
    ).toBeTruthy();
    expect(card("Compactions per session").getByText("—")).toBeTruthy();
    expect(screen.getByText("No turn times")).toBeTruthy();
    await userEvent.selectOptions(
      screen.getByRole("combobox", { name: "Date" }),
      "all",
    );
    await waitFor(() => expect(screen.queryByText(/^Previous:/)).toBeNull());
  });

  it("tells projects with one name apart and never shows a small cost as zero", async () => {
    const fixture = createBrowserFixtureClient(null);
    const error = vi.spyOn(console, "error");
    show({
      ...fixture,
      async getSetupMetrics(filters) {
        const response = await fixture.getSetupMetrics(filters);
        const base = response.current.projects[0]!;
        const api = (projectPath: string, model: string) => ({
          ...base,
          project: "api",
          projectPath,
          models: [
            { ...base.models[0]!, inputTokens: 100, cacheReadTokens: 0 },
            { ...base.models[0]!, model, inputTokens: 1, cacheReadTokens: 0 },
          ].map((row) => ({ ...row, cacheWriteTokens: 0, outputTokens: 1 })),
        });
        const projects = [
          { ...base, projectPath: "/work/web" },
          api("/work/one/api", "claude-opus-5-5"),
          api("/work/two/api", "unlisted-model"),
        ];
        return { ...response, current: { ...response.current, projects } };
      },
    });
    const table = await screen.findByRole("region", { name: "Projects" });
    const one = within(table).getByRole("row", { name: /\/work\/one\/api/ });
    expect(within(one).getByText("<$0.01")).toBeTruthy();
    const two = within(table).getByRole("row", { name: /\/work\/two\/api/ });
    expect(within(two).getByText("> $0.00")).toBeTruthy();
    // A name of its own needs no folder.
    expect(within(table).queryByText("/work/web")).toBeNull();
    expect(error).not.toHaveBeenCalled();
    error.mockRestore();
  });

  it("shows an empty state without history", async () => {
    show(createBrowserFixtureClient("empty-history"));
    expect(await screen.findByText("No activity")).toBeTruthy();
  });

  it("formats autonomy spans", () => {
    expect(durationText(null)).toBe("—");
    expect(durationText(45)).toBe("45s");
    expect(durationText(120)).toBe("2m");
    expect(durationText(194)).toBe("3m 14s");
    expect(durationText(3900)).toBe("1h 5m");
  });
});
