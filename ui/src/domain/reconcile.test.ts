import { describe, expect, it } from "vitest";

import type { ModelTokens } from "../contracts.js";
import { dashboardSessions } from "../fixtures/scenarios.js";
import {
  costText,
  formatMicros,
  listPrice,
  quotaPercent,
  tokenTotals,
  totalsByHarness,
} from "./reconcile.js";

function tokensWith(overrides: Partial<ModelTokens>): ModelTokens {
  return {
    model: "claude-opus-5-5",
    requests: 1,
    inputTokens: 100,
    outputTokens: 10,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    providerCostMicros: null,
    ...overrides,
  };
}

describe("usage totals", () => {
  it("adds up the models of each harness, in display order", () => {
    const models = [tokensWith({}), tokensWith({ model: null })];
    expect(
      totalsByHarness([
        { harness: "codex", sessions: 1_200, models },
        { harness: "claude_code", sessions: 2, models: [tokensWith({})] },
      ]),
    ).toEqual([
      {
        harness: "claude_code",
        sessions: 2,
        inputTokens: 100,
        outputTokens: 10,
        totalTokens: 110,
      },
      {
        harness: "codex",
        sessions: 1_200,
        inputTokens: 200,
        outputTokens: 20,
        totalTokens: 220,
      },
    ]);
  });

  it("preserves unknown metrics instead of manufacturing zero", () => {
    const unknown = tokensWith({ inputTokens: null });
    expect(tokenTotals([unknown])).toEqual({
      inputTokens: null,
      outputTokens: 10,
    });
    expect(tokenTotals([unknown, tokensWith({})]).inputTokens).toBe(100);
    const [silent] = totalsByHarness([
      { harness: "opencode", sessions: 3, models: [] },
    ]);
    expect(silent).toMatchObject({ sessions: 3, totalTokens: null });
  });

  it("prices tokens at API list prices, cache tiers included", () => {
    const opus = tokensWith({
      inputTokens: 3_000_000,
      outputTokens: 1_000_000,
      cacheReadTokens: 1_000_000,
      cacheWriteTokens: 1_000_000,
      providerCostMicros: 1,
    });
    // $4 input + $0.20 cache read + $5 cache write + $20 output per million.
    expect(listPrice([opus])?.micros).toBe(29_200_000);
  });

  it("prices requests by their own size, not by their sum", () => {
    const tokens = {
      model: "gpt-6.1-sol",
      requests: 10,
      inputTokens: 1_000_000,
      cacheReadTokens: 0,
      cacheWriteTokens: 0,
      outputTokens: 0,
      providerCostMicros: null,
    };
    // Ten 100k requests pay $2 per million; one of a million pays $4.
    expect(listPrice([tokens])).toEqual({ micros: 2_000_000, complete: true });
    expect(listPrice([{ ...tokens, requests: 1 }])?.micros).toBe(4_000_000);
    const effort = { ...tokens, model: "gemini-4-neon-high" };
    expect(listPrice([effort])?.micros).toBe(3_000_000);
    const unlisted = { ...tokens, model: "unlisted-model" };
    expect(listPrice([tokens, unlisted])).toEqual({
      micros: 2_000_000,
      complete: false,
    });
    expect(listPrice([unlisted])).toBeNull();
  });

  it("falls back to the harness cost only when the model has no list price", () => {
    const reported = tokensWith({
      model: "unlisted-model",
      providerCostMicros: 1_250_000,
    });
    const unpriced = tokensWith({ model: null });
    expect(listPrice([reported, unpriced])).toEqual({
      micros: 1_250_000,
      complete: false,
    });
    expect(listPrice([unpriced])).toBeNull();
    expect(listPrice([])).toEqual({ micros: 0, complete: true });
  });

  it("never writes a cost under a cent as zero", () => {
    expect(formatMicros(0)).toBe("$0.00");
    expect(formatMicros(1_575)).toBe("<$0.01");
    expect(formatMicros(9_999)).toBe("<$0.01");
    expect(formatMicros(10_000)).toBe("$0.01");
    expect(formatMicros(null)).toBe("Unknown");
  });

  it("says when a cost leaves out usage with no known price", () => {
    const priced = tokensWith({ inputTokens: 1_000_000, outputTokens: 0 });
    const unlisted = tokensWith({ model: "unlisted-model" });
    expect(costText([priced])).toBe("$4.00");
    expect(costText([priced, unlisted])).toBe("≥ $4.00");
    expect(costText([tokensWith({ outputTokens: 0 }), unlisted])).toBe(
      "> $0.00",
    );
    expect(costText([unlisted])).toBeNull();
  });

  it("renders a quota meter only when limit and remaining are both established", () => {
    const base = {
      name: "fixture",
      used: null,
      resetsAt: null,
      confidence: "unknown" as const,
      label: "unknown",
      provenance: dashboardSessions[0]!.provenance,
    };
    expect(quotaPercent({ ...base, limit: null, remaining: null })).toBeNull();
    expect(quotaPercent({ ...base, limit: 200, remaining: 72 })).toBe(36);
  });
});
