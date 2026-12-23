import { calcPrice } from "@pydantic/genai-prices";

import {
  HARNESS_ORDER,
  type Harness,
  type HarnessUsage,
  type ModelTokens,
  type QuotaFact,
} from "../contracts.js";

/** Token totals; null when nothing in view reported the metric. */
interface TokenTotals {
  readonly inputTokens: number | null;
  readonly outputTokens: number | null;
}

interface HarnessTotals extends TokenTotals {
  readonly harness: Harness;
  readonly sessions: number;
  readonly totalTokens: number | null;
}

function sumKnown(values: readonly (number | null)[]): number | null {
  const known = values.filter((value) => value !== null);
  return known.length === 0
    ? null
    : known.reduce((total, value) => total + value, 0);
}

export function tokenTotals(models: readonly ModelTokens[]): TokenTotals {
  return {
    inputTokens: sumKnown(models.map((model) => model.inputTokens)),
    outputTokens: sumKnown(models.map((model) => model.outputTokens)),
  };
}

/** Totals per harness that has sessions, in display order; an unused one has no bar. */
export function totalsByHarness(
  usage: readonly HarnessUsage[],
): readonly HarnessTotals[] {
  return HARNESS_ORDER.flatMap((harness) =>
    usage
      .filter((row) => row.harness === harness)
      .map(({ sessions, models }) => {
        const totals = tokenTotals(models);
        const { inputTokens: input, outputTokens: output } = totals;
        return {
          harness,
          sessions,
          ...totals,
          totalTokens:
            input === null || output === null ? null : input + output,
        };
      }),
  );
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

const MICROS_PER_CENT = 10_000;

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

/** Cost at list prices; "≥" when some of the usage has no known price. */
export function costText(models: readonly ModelTokens[]): string | null {
  const cost = listPrice(models);
  if (cost === null) return null;
  if (!cost.complete && cost.micros < MICROS_PER_CENT) return "> $0.00";
  return `${cost.complete ? "" : "≥ "}${formatMicros(cost.micros)}`;
}
