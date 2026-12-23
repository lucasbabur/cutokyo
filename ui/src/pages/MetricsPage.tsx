import { useEffect } from "react";

import { useCommands, useCommandResource } from "../commands/context.js";
import type {
  Harness,
  HarnessMetrics,
  SetupMetrics,
  SetupMetricsResponse,
  ToolCallFilters,
  TurnTime,
} from "../contracts.js";
import { HARNESS_NAMES, HarnessLabel } from "../components/HarnessMark.js";
import {
  EmptyState,
  ErrorState,
  LoadingState,
  PageHeader,
  formatDateTime,
} from "../components/Primitives.js";
import { RouteNotice } from "../components/Notices.js";
import {
  formatCompact,
  formatInteger,
  formatMicros,
  MICROS_PER_CENT,
  listPrice,
} from "../domain/reconcile.js";
import { routeHref } from "../router.js";
import {
  FilterBar,
  ToolCallDetail,
  ToolCallsPanel,
  percent,
  useToolCallFilters,
} from "./ToolCalls.js";

/** A ratio of two known sums, or null when nothing in view records it. */
interface Ratio {
  readonly part: number;
  readonly total: number;
}

function sumRatio(
  rows: readonly HarnessMetrics[],
  part: (row: HarnessMetrics) => number | null,
  total: (row: HarnessMetrics) => number | null,
): Ratio | null {
  let known = false;
  let partSum = 0;
  let totalSum = 0;
  for (const row of rows) {
    const p = part(row);
    const t = total(row);
    if (p === null || t === null) continue;
    known = true;
    partSum += p;
    totalSum += t;
  }
  return known ? { part: partSum, total: totalSum } : null;
}

function rateText(ratio: Ratio | null): string {
  return ratio === null ? "—" : percent(ratio.part, ratio.total);
}

function perHundredText(ratio: Ratio | null): string {
  if (ratio === null || ratio.total === 0) return "—";
  return ((ratio.part / ratio.total) * 100).toFixed(1);
}

function perSessionText(ratio: Ratio | null): string {
  if (ratio === null || ratio.total === 0) return "—";
  return (ratio.part / ratio.total).toFixed(2);
}

export function durationText(seconds: number | null): string {
  if (seconds === null) return "—";
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) {
    const rest = seconds % 60;
    return rest === 0 ? `${minutes}m` : `${minutes}m ${rest}s`;
  }
  const rest = minutes % 60;
  return rest === 0
    ? `${Math.floor(minutes / 60)}h`
    : `${Math.floor(minutes / 60)}h ${rest}m`;
}

const toolErrors = (rows: readonly HarnessMetrics[]) =>
  sumRatio(
    rows,
    (row) => row.failedToolCalls,
    (row) => row.finishedToolCalls,
  );
const interrupts = (rows: readonly HarnessMetrics[]) =>
  sumRatio(
    rows,
    (row) => row.interrupts,
    (row) => (row.interrupts === null ? null : row.humanMessages),
  );
const corrections = (rows: readonly HarnessMetrics[]) =>
  sumRatio(
    rows,
    (row) => row.corrections,
    (row) => row.humanMessages,
  );
const cacheHits = (rows: readonly HarnessMetrics[]) =>
  sumRatio(
    rows,
    (row) => row.cacheReadTokens,
    (row) => row.cacheInputTokens,
  );
const compactions = (rows: readonly HarnessMetrics[]) =>
  sumRatio(
    rows,
    (row) => row.compactions,
    (row) => (row.compactions === null ? null : row.sessions),
  );

const repeatedReads = (rows: readonly HarnessMetrics[]) =>
  sumRatio(
    rows,
    (row) => row.fileReads?.repeated ?? null,
    (row) => row.fileReads?.reads ?? null,
  );

interface Headline {
  readonly title: string;
  readonly value: (metrics: SetupMetrics) => string;
}

const HEADLINES: readonly Headline[] = [
  {
    title: "Tool error rate",
    value: (metrics) => rateText(toolErrors(metrics.harnesses)),
  },
  {
    title: "Interrupts per 100 messages",
    value: (metrics) => perHundredText(interrupts(metrics.harnesses)),
  },
  {
    title: "Corrections per 100 messages",
    value: (metrics) => perHundredText(corrections(metrics.harnesses)),
  },
  {
    title: "Cache hit rate",
    value: (metrics) => rateText(cacheHits(metrics.harnesses)),
  },
  {
    title: "Compactions per session",
    value: (metrics) => perSessionText(compactions(metrics.harnesses)),
  },
];

export function MetricsPage({
  toolName,
}: {
  readonly toolName: string | null;
}) {
  const [filters, setFilters] = useToolCallFilters();
  return toolName === null ? (
    <MetricsOverview filters={filters} onFiltersChange={setFilters} />
  ) : (
    <ToolCallDetail
      key={toolName}
      toolName={toolName}
      filters={filters}
      onFiltersChange={setFilters}
    />
  );
}

function MetricsOverview({
  filters,
  onFiltersChange,
}: {
  readonly filters: ToolCallFilters;
  readonly onFiltersChange: (next: ToolCallFilters) => void;
}) {
  const commands = useCommands();
  const resource = useCommandResource(
    () => commands.getSetupMetrics(filters),
    JSON.stringify(filters),
  );
  useEffect(
    () => commands.onHistoryImported(resource.reload),
    [commands, resource.reload],
  );

  return (
    <div
      className={`page ${resource.state === "loading" ? "is-refreshing" : ""}`}
    >
      <PageHeader title="Metrics" />
      <section className="toolbar toolbar--wrap" aria-label="Metric filters">
        <FilterBar filters={filters} onChange={onFiltersChange} />
      </section>
      {resource.state === "error" ? (
        <ErrorState
          title="Metrics are unavailable"
          error={resource.error}
          onRetry={resource.reload}
        />
      ) : null}
      {resource.data === null ? (
        resource.state === "loading" ? (
          <LoadingState label="Measuring your setup" />
        ) : null
      ) : (
        <MetricsContent data={resource.data} filters={filters} />
      )}
    </div>
  );
}

function MetricsContent({
  data,
  filters,
}: {
  readonly data: SetupMetricsResponse;
  readonly filters: ToolCallFilters;
}) {
  const { current, previous } = data;
  if (current.harnesses.length === 0) {
    return (
      <>
        <RouteNotice meta={data.meta} />
        <EmptyState
          title="No activity"
          description="No captured sessions match these filters."
        />
      </>
    );
  }
  return (
    <>
      <RouteNotice meta={data.meta} />
      <section className="stat-grid metrics-grid" aria-label="Headline metrics">
        {HEADLINES.map((headline) => (
          <article className="stat-card" key={headline.title}>
            <div className="stat-card__topline">
              <span>{headline.title}</span>
            </div>
            <strong className="stat-card__value">
              {headline.value(current)}
            </strong>
            {previous === null ? null : (
              <p>Previous: {headline.value(previous)}</p>
            )}
          </article>
        ))}
        <article className="stat-card">
          <div className="stat-card__topline">
            <span>Autonomy span</span>
          </div>
          <ul className="metrics-autonomy" aria-label="Median autonomy span">
            {current.harnesses.map((row) => (
              <li key={row.harness}>
                <span>{HARNESS_NAMES[row.harness]}</span>
                <strong>{durationText(row.medianAutonomySeconds)}</strong>
              </li>
            ))}
          </ul>
        </article>
      </section>

      <div className="dashboard-grid">
        <HarnessTable
          rows={current.harnesses}
          previous={previous?.harnesses ?? null}
        />
        <TurnTimePanel
          rows={current.harnesses}
          previous={previous?.harnesses ?? null}
        />
        <SlowPrograms metrics={current} />
        <PersonWaits
          rows={current.harnesses}
          previous={previous?.harnesses ?? null}
        />
        <ToolCallsPanel filters={filters} />
        <RepeatFailures metrics={current} />
        <McpServers metrics={current} />
        <Projects metrics={current} />
        <UnusedList
          id="unused-skills"
          title="Unused skills"
          names={data.unusedSkills}
        />
        <UnusedList
          id="unused-mcp"
          title="Unused MCP servers"
          names={data.unusedMcpServers}
        />
      </div>
    </>
  );
}

function HarnessTable({
  rows,
  previous,
}: {
  readonly rows: readonly HarnessMetrics[];
  readonly previous: readonly HarnessMetrics[] | null;
}) {
  const before = (harness: Harness) =>
    previous?.find((row) => row.harness === harness) ?? null;
  return (
    <section
      className="panel panel--span-2"
      aria-labelledby="harness-metrics-heading"
    >
      <div className="panel__header">
        <h2 id="harness-metrics-heading">By harness</h2>
      </div>
      <div className="tool-table-scroll">
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Harness</th>
              <th scope="col" className="numeric">
                Sessions
              </th>
              <th scope="col" className="numeric">
                Tool errors
              </th>
              <th scope="col" className="numeric">
                Interrupts /100
              </th>
              <th scope="col" className="numeric">
                Corrections /100
              </th>
              <th scope="col" className="numeric">
                Autonomy
              </th>
              <th scope="col" className="numeric">
                Cache hit
              </th>
              <th scope="col" className="numeric">
                Compactions /session
              </th>
              <th scope="col" className="numeric">
                Repeated reads
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => {
              const old = before(row.harness);
              const cell = (
                value: (rows: readonly HarnessMetrics[]) => string,
              ) => (
                <td className="numeric">
                  {value([row])}
                  {old === null ? null : (
                    <span className="metrics-previous">{value([old])}</span>
                  )}
                </td>
              );
              return (
                <tr key={row.harness}>
                  <th scope="row">
                    <HarnessLabel harness={row.harness} />
                  </th>
                  <td className="numeric">{formatInteger(row.sessions)}</td>
                  {cell((r) => rateText(toolErrors(r)))}
                  {cell((r) => perHundredText(interrupts(r)))}
                  {cell((r) => perHundredText(corrections(r)))}
                  {cell((r) =>
                    durationText(r[0]?.medianAutonomySeconds ?? null),
                  )}
                  {cell((r) => rateText(cacheHits(r)))}
                  {cell((r) => perSessionText(compactions(r)))}
                  {cell((r) => rateText(repeatedReads(r)))}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}

const TURN_PARTS: readonly {
  readonly label: string;
  readonly seconds: (time: TurnTime) => number;
}[] = [
  {
    label: "Model",
    seconds: (time) => time.turnSeconds - time.waitingSeconds,
  },
  { label: "Commands", seconds: (time) => time.commandSeconds },
  { label: "Polling", seconds: (time) => time.pollingSeconds },
  { label: "Subagents", seconds: (time) => time.agentSeconds },
  { label: "You", seconds: (time) => time.personSeconds },
  { label: "Other tools", seconds: (time) => time.otherToolSeconds },
];

function TurnTimePanel({
  rows,
  previous,
}: {
  readonly rows: readonly HarnessMetrics[];
  readonly previous: readonly HarnessMetrics[] | null;
}) {
  const part = (
    source: readonly HarnessMetrics[],
    seconds: (time: TurnTime) => number,
  ) =>
    sumRatio(
      source,
      (row) => (row.turnTime === null ? null : seconds(row.turnTime)),
      (row) => row.turnTime?.turnSeconds ?? null,
    );
  const total = part(rows, (time) => time.turnSeconds);
  return (
    <section className="panel" aria-labelledby="turn-time-heading">
      <div className="panel__header">
        <h2 id="turn-time-heading">
          Turn time
          {total === null ? null : ` · ${durationText(total.total)}`}
        </h2>
      </div>
      {total === null ? (
        <EmptyState
          compact
          title="No turn times"
          description="No finished turn was recorded in this window."
        />
      ) : (
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Spent on</th>
              <th scope="col" className="numeric">
                Time
              </th>
              <th scope="col" className="numeric">
                Share
              </th>
            </tr>
          </thead>
          <tbody>
            {TURN_PARTS.map(({ label, seconds }) => {
              const now = part(rows, seconds);
              const before = previous === null ? null : part(previous, seconds);
              return (
                <tr key={label}>
                  <th scope="row">{label}</th>
                  <td className="numeric">{durationText(now?.part ?? null)}</td>
                  <td className="numeric">
                    {rateText(now)}
                    {before === null ? null : (
                      <span className="metrics-previous">
                        {rateText(before)}
                      </span>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}

function PersonWaits({
  rows,
  previous,
}: {
  readonly rows: readonly HarnessMetrics[];
  readonly previous: readonly HarnessMetrics[] | null;
}) {
  const waited = rows.filter(
    ({ personWait }) => personWait.waits + personWait.longWaits > 0,
  );
  return (
    <section className="panel" aria-labelledby="person-waits-heading">
      <div className="panel__header">
        <h2 id="person-waits-heading">Waiting for you</h2>
      </div>
      {waited.length === 0 ? (
        <EmptyState
          compact
          title="No waits"
          description="No agent worked a minute and then waited for a reply."
        />
      ) : (
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Harness</th>
              <th scope="col" className="numeric">
                Median
              </th>
              <th scope="col" className="numeric">
                Total
              </th>
              <th scope="col" className="numeric">
                Over 1h
              </th>
            </tr>
          </thead>
          <tbody>
            {waited.map(({ harness, personWait }) => {
              const before = previous?.find((row) => row.harness === harness);
              return (
                <tr key={harness}>
                  <th scope="row">
                    <HarnessLabel harness={harness} />
                  </th>
                  <td className="numeric">
                    {durationText(personWait.medianSeconds)}
                    {before === undefined ? null : (
                      <span className="metrics-previous">
                        {durationText(before.personWait.medianSeconds)}
                      </span>
                    )}
                  </td>
                  <td className="numeric">
                    {durationText(personWait.seconds)}
                    {before === undefined ? null : (
                      <span className="metrics-previous">
                        {durationText(before.personWait.seconds)}
                      </span>
                    )}
                  </td>
                  <td className="numeric">
                    {formatInteger(personWait.longWaits)}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}

function SlowPrograms({ metrics }: { readonly metrics: SetupMetrics }) {
  return (
    <section className="panel" aria-labelledby="slow-programs-heading">
      <div className="panel__header">
        <h2 id="slow-programs-heading">Slowest programs</h2>
      </div>
      {metrics.slowPrograms.length === 0 ? (
        <EmptyState
          compact
          title="No slow programs"
          description="No shell command took a second or more."
        />
      ) : (
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Program</th>
              <th scope="col" className="numeric">
                Calls
              </th>
              <th scope="col" className="numeric">
                Total
              </th>
              <th scope="col" className="numeric">
                Longest
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.slowPrograms.map((row) => (
              <tr key={row.program}>
                <th scope="row">
                  <a href={routeHref("/metrics", row.toolName)}>
                    {row.program}
                  </a>
                </th>
                <td className="numeric">{formatInteger(row.calls)}</td>
                <td className="numeric">{durationText(row.seconds)}</td>
                <td className="numeric">{durationText(row.longestSeconds)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function RepeatFailures({ metrics }: { readonly metrics: SetupMetrics }) {
  return (
    <section className="panel" aria-labelledby="repeat-failures-heading">
      <div className="panel__header">
        <h2 id="repeat-failures-heading">Repeat failures</h2>
      </div>
      {metrics.repeatFailures.length === 0 ? (
        <EmptyState
          compact
          title="No repeat failures"
          description="No program failed three or more times."
        />
      ) : (
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Program</th>
              <th scope="col" className="numeric">
                Failures
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.repeatFailures.map((row) => (
              <tr key={row.program}>
                <th scope="row">
                  <a href={routeHref("/metrics", row.toolName)}>
                    {row.program}
                  </a>
                </th>
                <td className="numeric">{formatInteger(row.failures)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function McpServers({ metrics }: { readonly metrics: SetupMetrics }) {
  return (
    <section className="panel" aria-labelledby="mcp-servers-heading">
      <div className="panel__header">
        <h2 id="mcp-servers-heading">MCP servers</h2>
      </div>
      {metrics.mcpServers.length === 0 ? (
        <EmptyState
          compact
          title="No MCP calls"
          description="No MCP tool was called in this window."
        />
      ) : (
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Server</th>
              <th scope="col" className="numeric">
                Calls
              </th>
              <th scope="col" className="numeric">
                Error rate
              </th>
              <th scope="col" className="numeric">
                Last worked
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.mcpServers.map((row) => (
              <tr key={row.server}>
                <th scope="row">{row.server}</th>
                <td className="numeric">{formatInteger(row.calls)}</td>
                <td className="numeric">{percent(row.failed, row.calls)}</td>
                <td className="numeric">
                  {row.lastSucceededAt === null
                    ? "Never"
                    : formatDateTime(row.lastSucceededAt)}
                  {row.failuresSince === 0 ? null : (
                    <span className="metrics-failing">
                      {formatInteger(row.failuresSince)} failed since
                    </span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

/** Cost at list prices; "≥" when some of the usage has no known price. */
function costText(project: SetupMetrics["projects"][number]): string {
  const cost = listPrice(project.models);
  if (cost === null) return "—";
  if (!cost.complete && cost.micros < MICROS_PER_CENT) return "> $0.00";
  return `${cost.complete ? "" : "≥ "}${formatMicros(cost.micros)}`;
}

function Projects({ metrics }: { readonly metrics: SetupMetrics }) {
  const names = metrics.projects.map((row) => row.project);
  const shared = (name: string | null) =>
    names.indexOf(name) !== names.lastIndexOf(name);
  return (
    <section className="panel panel--span-2" aria-labelledby="projects-heading">
      <div className="panel__header">
        <h2 id="projects-heading">Projects</h2>
      </div>
      {metrics.projects.length === 0 ? (
        <EmptyState
          compact
          title="No token usage"
          description="No session reported usage in this window."
        />
      ) : (
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Project</th>
              <th scope="col" className="numeric">
                Sessions
              </th>
              <th scope="col" className="numeric">
                Input tokens
              </th>
              <th scope="col" className="numeric">
                Output tokens
              </th>
              <th scope="col" className="numeric">
                At list price
              </th>
              <th scope="col" className="numeric">
                Agents busy
              </th>
              <th scope="col" className="numeric">
                Waiting for you
              </th>
            </tr>
          </thead>
          <tbody>
            {metrics.projects.map((row) => (
              <tr key={`${row.project ?? ""}\n${row.projectPath ?? ""}`}>
                <th scope="row">
                  {row.project ?? "No project"}
                  {shared(row.project) && row.projectPath !== null ? (
                    <span className="metrics-path">{row.projectPath}</span>
                  ) : null}
                </th>
                <td className="numeric">{formatInteger(row.sessions)}</td>
                <td className="numeric">{formatCompact(row.inputTokens)}</td>
                <td className="numeric">{formatCompact(row.outputTokens)}</td>
                <td className="numeric">{costText(row)}</td>
                <td className="numeric">{durationText(row.busySeconds)}</td>
                <td className="numeric">
                  {durationText(row.personWaitSeconds)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function UnusedList({
  id,
  title,
  names,
}: {
  readonly id: string;
  readonly title: string;
  readonly names: readonly string[] | null;
}) {
  return (
    <section className="panel" aria-labelledby={`${id}-heading`}>
      <div className="panel__header">
        <h2 id={`${id}-heading`}>
          {title}
          {names === null ? null : ` · ${formatInteger(names.length)}`}
        </h2>
      </div>
      {names === null ? (
        <EmptyState
          compact
          title="Inventory unavailable"
          description="Installed items could not be read."
        />
      ) : names.length === 0 ? (
        <EmptyState
          compact
          title="Everything was used"
          description="Every installed item was called in this window."
        />
      ) : (
        <ul className="metrics-names">
          {names.map((name) => (
            <li key={name}>{name}</li>
          ))}
        </ul>
      )}
    </section>
  );
}
