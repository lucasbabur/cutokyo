import { describe, expect, it } from "vitest";

import type { SessionRecord, UsageRecord } from "../contracts.js";
import { dashboardSessions } from "../fixtures/scenarios.js";
import {
  estimateCost,
  formatMicros,
  listPrice,
  quotaPercent,
  reconcileUsage,
  usageByHarness,
} from "./reconcile.js";

function usageWith(
  overrides: Partial<UsageRecord>,
  sourceTier: number,
): UsageRecord {
  const base = dashboardSessions[0]?.usage[0];
  if (base === undefined) throw new Error("Fixture usage is missing.");
  return {
    ...base,
    ...overrides,
    provenance: { ...base.provenance, sourceTier },
  };
}

function sessionWithUsage(...usage: UsageRecord[]): SessionRecord {
  const base = dashboardSessions[0];
  if (base === undefined) throw new Error("Fixture session is missing.");
  return { ...base, usage };
}

describe("usage reconciliation", () => {
  it("reconciles fixture totals used by the chart and raw table", () => {
    const totals = reconcileUsage(dashboardSessions);
    expect(totals.inputTokens).toMatchObject({
      value: 184_200,
      unknownRecords: 0,
    });
    expect(totals.outputTokens).toMatchObject({
      value: 42_810,
      unknownRecords: 0,
    });
    expect(
      usageByHarness(dashboardSessions).map((row) => row.totalTokens),
    ).toEqual([81_000, 95_510, 50_500]);
  });

  it("counts the best source once and retains its duplicate key", () => {
    const lowerPriority = usageWith(
      { nativeUsageKey: "native-request", inputTokens: 900 },
      8,
    );
    const winner = usageWith(
      { nativeUsageKey: "native-request", inputTokens: 100 },
      3,
    );
    const totals = reconcileUsage([
      sessionWithUsage(lowerPriority),
      { ...sessionWithUsage(winner), id: "second-session" },
    ]);
    expect(totals.inputTokens.value).toBe(100);
    expect(totals.records).toEqual([winner]);
    expect(totals.duplicateKeys).toEqual(["native-request"]);
  });

  it("preserves unknown metrics instead of manufacturing zero", () => {
    const unknown = usageWith(
      { inputTokens: null, outputTokens: null, cacheReadTokens: null },
      1,
    );
    const totals = reconcileUsage([sessionWithUsage(unknown)]);
    expect(totals.inputTokens).toEqual({
      value: null,
      knownRecords: 0,
      unknownRecords: 1,
    });
    expect(
      usageByHarness([sessionWithUsage(unknown)])[0]?.totalTokens,
    ).toBeNull();
  });

  it("prices tokens at API list prices, cache tiers included", () => {
    const opus = usageWith(
      {
        nativeUsageKey: "opus",
        model: "claude-opus-5-5",
        inputTokens: 3_000_000,
        outputTokens: 1_000_000,
        cacheReadTokens: 1_000_000,
        cacheWriteTokens: 1_000_000,
        providerCostMicros: 1,
      },
      1,
    );
    // $4 input + $0.20 cache read + $5 cache write + $20 output per million.
    expect(estimateCost([sessionWithUsage(opus)])).toBe(29_200_000);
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
    const reported = usageWith(
      {
        nativeUsageKey: "reported",
        model: "unlisted-model",
        providerCostMicros: 1_250_000,
      },
      1,
    );
    const unpriced = usageWith(
      { nativeUsageKey: "unpriced", model: null, providerCostMicros: null },
      1,
    );
    expect(estimateCost([sessionWithUsage(reported, unpriced)])).toBe(
      1_250_000,
    );
    expect(estimateCost([sessionWithUsage(unpriced)])).toBeNull();
    expect(estimateCost([])).toBe(0);
  });

  it("never writes a cost under a cent as zero", () => {
    expect(formatMicros(0)).toBe("$0.00");
    expect(formatMicros(1_575)).toBe("<$0.01");
    expect(formatMicros(9_999)).toBe("<$0.01");
    expect(formatMicros(10_000)).toBe("$0.01");
    expect(formatMicros(null)).toBe("Unknown");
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
