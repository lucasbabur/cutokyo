import { calcPrice } from "@pydantic/genai-prices";

import {
  HARNESS_ORDER,
  type Harness,
  type ModelTokens,
  type QuotaFact,
  type SessionRecord,
  type UsageRecord,
} from "../contracts.js";

interface OptionalTotal {
  readonly value: number | null;
  readonly knownRecords: number;
  readonly unknownRecords: number;
}

export interface UsageReconciliation {
  readonly inputTokens: OptionalTotal;
  readonly outputTokens: OptionalTotal;
  readonly cacheReadTokens: OptionalTotal;
  readonly cacheWriteTokens: OptionalTotal;
  readonly providerCostMicros: OptionalTotal;
  readonly records: readonly UsageRecord[];
  readonly duplicateKeys: readonly string[];
  readonly sessions: number;
}

export interface HarnessUsage {
  readonly harness: Harness;
  readonly sessionCount: number;
  readonly inputTokens: number | null;
  readonly outputTokens: number | null;
  readonly totalTokens: number | null;
}

function totalOptional(
  records: readonly UsageRecord[],
  select: (record: UsageRecord) => number | null,
): OptionalTotal {
  const values = records.map(select);
  const known = values.filter((value): value is number => value !== null);
  return {
    value:
      known.length === 0
        ? null
        : known.reduce((total, value) => total + value, 0),
    knownRecords: known.length,
    unknownRecords: values.length - known.length,
  };
}

/**
 * Reconciles by native usage identity. A lower source-tier number wins; conflicting
 * observations remain countable evidence but never enter totals twice.
 */
export function reconcileUsage(
  sessions: readonly SessionRecord[],
): UsageReconciliation {
  const winners = new Map<string, UsageRecord>();
  const duplicates = new Set<string>();
  for (const session of sessions) {
    for (const record of session.usage) {
      const current = winners.get(record.nativeUsageKey);
      if (current === undefined) {
        winners.set(record.nativeUsageKey, record);
      } else {
        duplicates.add(record.nativeUsageKey);
        if (record.provenance.sourceTier < current.provenance.sourceTier) {
          winners.set(record.nativeUsageKey, record);
        }
      }
    }
  }
  const records = [...winners.values()];
  return {
    inputTokens: totalOptional(records, (record) => record.inputTokens),
    outputTokens: totalOptional(records, (record) => record.outputTokens),
    cacheReadTokens: totalOptional(records, (record) => record.cacheReadTokens),
    cacheWriteTokens: totalOptional(
      records,
      (record) => record.cacheWriteTokens,
    ),
    providerCostMicros: totalOptional(
      records,
      (record) => record.providerCostMicros,
    ),
    records,
    duplicateKeys: [...duplicates].sort(),
    sessions: sessions.length,
  };
}

/** Usage per harness that has sessions in view; an unused harness has no bar. */
export function usageByHarness(
  sessions: readonly SessionRecord[],
): readonly HarnessUsage[] {
  return HARNESS_ORDER.flatMap((harness) => {
    const harnessSessions = sessions.filter(
      (session) => session.harness === harness,
    );
    if (harnessSessions.length === 0) return [];
    const totals = reconcileUsage(harnessSessions);
    const input = totals.inputTokens.value;
    const output = totals.outputTokens.value;
    return [
      {
        harness,
        sessionCount: harnessSessions.length,
        inputTokens: input,
        outputTokens: output,
        totalTokens: input === null || output === null ? null : input + output,
      },
    ];
  });
}

/** Antigravity names the thinking effort after the model. */
const EFFORT_SUFFIX = /-(?:minimal|low|medium|high|xhigh)$/;

/**
 * List price of a group of similar requests. Long requests cost more per token, so
 * the average request is priced and multiplied, never the sum as one huge request.
 */
function apiCostMicros(tokens: ModelTokens): number | null {
  if (tokens.model === null || tokens.requests === 0) return null;
  const average = (value: number | null) => (value ?? 0) / tokens.requests;
  const usage = {
    input_tokens: average(tokens.inputTokens),
    output_tokens: average(tokens.outputTokens),
    cache_read_tokens: average(tokens.cacheReadTokens),
    cache_write_tokens: average(tokens.cacheWriteTokens),
  };
  try {
    const price =
      calcPrice(usage, tokens.model) ??
      calcPrice(usage, tokens.model.replace(EFFORT_SUFFIX, ""));
    return price === null
      ? null
      : price.total_price * tokens.requests * 1_000_000;
  } catch {
    return null;
  }
}

/** A cost at list prices; `complete` is false when some usage has no known price. */
interface ListPrice {
  readonly micros: number;
  readonly complete: boolean;
}

/**
 * Approximates what usage would cost at public API list prices. Models without a list
 * price fall back to the harness-reported cost, if any. Usage with no price at all is
 * unknown, never $0.
 */
export function listPrice(models: readonly ModelTokens[]): ListPrice | null {
  const used = models.filter(
    (model) => model.inputTokens !== 0 || model.outputTokens !== 0,
  );
  const costs = used.map(
    (model) => apiCostMicros(model) ?? model.providerCostMicros,
  );
  const known = costs.filter((cost) => cost !== null);
  if (known.length === 0 && used.length > 0) return null;
  return {
    micros: Math.round(known.reduce((total, cost) => total + cost, 0)),
    complete: known.length === costs.length,
  };
}

/** Approximates what the view would cost at public API list prices. */
export function estimateCost(
  sessions: readonly SessionRecord[],
): number | null {
  return listPrice(reconcileUsage(sessions).records)?.micros ?? null;
}

export function quotaPercent(quota: QuotaFact): number | null {
  if (quota.limit === null || quota.remaining === null || quota.limit <= 0)
    return null;
  return Math.max(0, Math.min(100, (quota.remaining / quota.limit) * 100));
}

export function formatInteger(value: number | null): string {
  return value === null
    ? "Unknown"
    : new Intl.NumberFormat("en-US").format(value);
}

export function formatCompact(value: number | null): string {
  if (value === null) return "Unknown";
  return new Intl.NumberFormat("en-US", {
    notation: "compact",
    maximumFractionDigits: 1,
  }).format(value);
}

export const MICROS_PER_CENT = 10_000;

/** Money with two decimals; an amount under a cent says so. */
export function formatMicros(value: number | null, currency = "USD"): string {
  if (value === null) return "Unknown";
  const format = new Intl.NumberFormat("en-US", {
    style: "currency",
    currency,
    maximumFractionDigits: 2,
  });
  // A real cost must not read as free.
  if (value > 0 && value < MICROS_PER_CENT) return `<${format.format(0.01)}`;
  return format.format(value / 1_000_000);
}
