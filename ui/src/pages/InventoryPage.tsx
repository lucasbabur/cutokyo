import {
  Activity,
  AlertTriangle,
  Copy,
  LayoutGrid,
  Plus,
  RefreshCw,
  Search,
} from "lucide-react";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";

import { useCommands, useCommandResource } from "../commands/context.js";
import {
  HARNESS_ORDER,
  type Harness,
  type InventoryItem,
  type InventoryKind,
  type McpCheck,
} from "../contracts.js";
import { CopySkills } from "../components/CopySkills.js";
import { useAnnounce } from "../components/Announcer.js";
import { HARNESS_NAMES, HarnessMark } from "../components/HarnessMark.js";
import {
  InventoryManager,
  type InstallRequest,
  type LeaveGuard,
} from "../components/InventoryManager.js";
import { KIND_LABEL, KindIcon } from "../components/KindIcon.js";
import { McpStatusBadge, worstCheck } from "../components/McpStatus.js";
import {
  Button,
  EmptyState,
  ErrorState,
  LoadingState,
  SuccessMessage,
} from "../components/Primitives.js";
import { LITERAL_TEXT } from "../domain/literalText.js";
import { RouteNotice } from "../components/Notices.js";

const SECTIONS: readonly {
  readonly kind: InventoryKind;
  readonly label: string;
}[] = [
  { kind: "skill", label: "Skills" },
  { kind: "mcp", label: "MCP servers" },
  { kind: "hook", label: "Hooks" },
  { kind: "plugin", label: "Plugins" },
  { kind: "instruction", label: "Instructions" },
];

const ROUTINE_STATES = new Set(["enabled", "installed", "configured"]);
/** A switched-off MCP server is a choice, not a problem, and its switch shows it. */
const unusualState = (item: InventoryItem) =>
  !ROUTINE_STATES.has(item.state) &&
  !(item.kind === "mcp" && item.state === "disabled");
const switchable = (item: InventoryItem) =>
  item.kind === "mcp" && !item.managedByCutokyo;
/** Mirrors the core install planner: hooks and plugins never convert. */
const PORTABLE_KINDS = new Set<InventoryKind>(["skill", "mcp", "instruction"]);

type Filter =
  "all" | "attention" | "gaps" | InventoryKind | `harness:${Harness}`;

/** Every installation of one tool (same kind and name) across harnesses. */
interface Tool {
  readonly key: string;
  readonly kind: InventoryKind;
  readonly name: string;
  readonly items: readonly InventoryItem[];
}

const harnessesOf = (tool: Tool) =>
  new Set(tool.items.flatMap((item) => item.harnesses));
const needsAttention = (tool: Tool) => tool.items.some(unusualState);
const portable = (tool: Tool) =>
  PORTABLE_KINDS.has(tool.kind) &&
  tool.items.some((item) => !item.managedByCutokyo);
const offIn = (tool: Tool, harness: Harness) =>
  tool.items.some(
    (item) =>
      item.harnesses.includes(harness) &&
      item.kind === "mcp" &&
      item.state === "disabled",
  );
const hasGap = (tool: Tool) =>
  portable(tool) && harnessesOf(tool).size < HARNESS_ORDER.length;

function groupTools(items: readonly InventoryItem[]): Tool[] {
  const tools = new Map<string, InventoryItem[]>();
  for (const item of items) {
    const key = `${item.kind}:${item.name}`;
    tools.set(key, [...(tools.get(key) ?? []), item]);
  }
  return [...tools.entries()]
    .map(([key, entries]) => ({
      key,
      kind: entries[0]!.kind,
      name: entries[0]!.name,
      items: entries,
    }))
    .sort((a, b) => a.name.localeCompare(b.name));
}

function matchesFilter(tool: Tool, filter: Filter): boolean {
  if (filter === "all") return true;
  if (filter === "attention") return needsAttention(tool);
  if (filter === "gaps") return hasGap(tool);
  if (filter.startsWith("harness:")) {
    return harnessesOf(tool).has(filter.slice("harness:".length) as Harness);
  }
  return tool.kind === filter;
}

export function InventoryPage() {
  const commands = useCommands();
  const resource = useCommandResource(
    () => commands.getInventory(),
    "inventory",
  );
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [installRequest, setInstallRequest] = useState<InstallRequest | null>(
    null,
  );
  const [receipt, setReceipt] = useState<string | null>(null);
  useEffect(() => {
    if (receipt === null) return;
    const timer = globalThis.setTimeout(() => setReceipt(null), 6000);
    return () => globalThis.clearTimeout(timer);
  }, [receipt]);
  const [toggleError, setToggleError] = useState<string | null>(null);
  const [copying, setCopying] = useState(false);
  const [toggling, setToggling] = useState<ReadonlySet<string>>(new Set());
  const [checks, setChecks] = useState<ReadonlyMap<string, McpCheck>>(
    new Map(),
  );
  /** The server being checked, "all", or null when idle. */
  const [checking, setChecking] = useState<string | null>(null);
  const announce = useAnnounce();
  const rowButtons = useRef(new Map<string, HTMLButtonElement>());
  const leaveGuard = useRef<LeaveGuard>(null);

  if (resource.state === "loading" && resource.data === null) {
    return <LoadingState label="Discovering installed agent infrastructure" />;
  }
  if (resource.state === "error" && resource.data === null) {
    return (
      <ErrorState
        title="Inventory is unavailable"
        error={resource.error}
        onRetry={resource.reload}
      />
    );
  }
  const data = resource.data;
  if (data === null) return null;

  const terms = query.toLocaleLowerCase().trim().split(/\s+/).filter(Boolean);
  const searched = groupTools(
    data.items.filter((item) => {
      const text = [item.name, item.description, item.origin, item.scope]
        .join(" ")
        .toLocaleLowerCase();
      return terms.every((term) => text.includes(term));
    }),
  );
  const visible = searched.filter((tool) => matchesFilter(tool, filter));
  const selected =
    groupTools(data.items).find((tool) => tool.key === selectedKey) ?? null;
  const selectedItem =
    selected?.items.find((item) => item.id === selectedId) ??
    selected?.items[0] ??
    null;

  const select = (tool: Tool, item?: InventoryItem) => {
    setReceipt(null);
    setInstallRequest(null);
    setSelectedKey(tool.key);
    setSelectedId((item ?? tool.items[0]!).id);
  };
  /** Opens a tool from the list; the open panel first asks about unsaved edits. */
  const open = (tool: Tool, harness?: Harness) => {
    const show = () => {
      select(tool);
      if (harness !== undefined) {
        setInstallRequest({ harness, nonce: Date.now() });
      }
    };
    if (leaveGuard.current === null || tool.items[0]?.id === selectedItem?.id) {
      show();
    } else leaveGuard.current(show);
  };
  const complete = (message: string) => {
    setInstallRequest(null);
    setReceipt(message);
    announce(message);
    resource.reload();
  };
  /** Turns every switchable installation of a tool on or off, in order. */
  const toggle = async (
    key: string,
    items: readonly InventoryItem[],
    on: boolean,
  ) => {
    setToggleError(null);
    setToggling((current) => new Set(current).add(key));
    try {
      let message = "";
      for (const item of items.filter(switchable)) {
        if ((item.state !== "disabled") === on) continue;
        const document = await commands.getInventoryDocument(item.id);
        const result = await commands.setInventoryItemEnabled(
          item.id,
          document.revision,
          on,
        );
        if (!result.ok || result.status !== "success") {
          throw new Error(result.message);
        }
        message = result.message;
      }
      if (message !== "") complete(message);
    } catch (reason) {
      setToggleError(reason instanceof Error ? reason.message : String(reason));
      resource.reload();
    } finally {
      setToggling((current) => {
        const next = new Set(current);
        next.delete(key);
        return next;
      });
    }
  };
  const check = async (itemId: string | null) => {
    setToggleError(null);
    setChecking(itemId ?? "all");
    try {
      const results = await commands.checkMcpServers(itemId);
      setChecks(
        (current) =>
          new Map([
            ...(itemId === null ? [] : current),
            ...results.map((result) => [result.itemId, result] as const),
          ]),
      );
      const up = results.filter((result) => result.status === "up").length;
      announce(`${up} of ${results.length} MCP servers are up.`);
    } catch (reason) {
      setToggleError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setChecking(null);
    }
  };
  const count = (predicate: (tool: Tool) => boolean) =>
    searched.filter(predicate).length;
  const attention = count(needsAttention);

  const railButton = (
    id: Filter,
    label: string,
    icon: ReactNode,
    total: number,
    className = "",
  ) => (
    <button
      type="button"
      key={id}
      className={`tool-rail__item ${className}`}
      aria-pressed={filter === id}
      onClick={() => setFilter(id)}
    >
      {icon}
      <span className="tool-rail__label">{label}</span>
      <span className="tool-rail__count">{total}</span>
    </button>
  );

  return (
    <div className="page page--tools">
      <header className="tools-header">
        <h1 tabIndex={-1} data-page-heading>
          Agent tools
        </h1>
        <label className="search-field tools-header__search">
          <Search aria-hidden="true" />
          <input
            {...LITERAL_TEXT}
            type="search"
            aria-label="Search installed tools"
            value={query}
            onChange={(event) => setQuery(event.currentTarget.value)}
            placeholder="Search tools"
          />
        </label>
        {data.items.some((item) => item.kind === "mcp") ? (
          <Button
            size="small"
            title="Start or contact each of your MCP servers once"
            disabled={checking !== null}
            onClick={() => void check(null)}
          >
            <Activity aria-hidden="true" />
            {checking === "all" ? "Checking…" : "Check MCP servers"}
          </Button>
        ) : null}
        <Button size="small" onClick={() => setCopying(true)}>
          <Copy aria-hidden="true" />
          Copy skills
        </Button>
        <Button
          size="small"
          aria-label="Rescan installations"
          title="Rescan installations"
          disabled={resource.state === "loading"}
          onClick={resource.reload}
        >
          <RefreshCw aria-hidden="true" />
        </Button>
      </header>
      {copying ? (
        <CopySkills
          present={new Set(data.items.flatMap((item) => item.harnesses))}
          onClose={() => setCopying(false)}
          onComplete={(message) => {
            setCopying(false);
            complete(message);
          }}
        />
      ) : null}
      <RouteNotice meta={data.meta} />
      {resource.state === "error" ? (
        <ErrorState
          title="Installations could not be refreshed"
          error={resource.error}
          onRetry={resource.reload}
        />
      ) : null}
      {receipt === null ? null : (
        <div className="toast">
          <SuccessMessage>{receipt}</SuccessMessage>
        </div>
      )}
      {toggleError === null ? null : (
        <p className="form-error tools-error" role="alert">
          {toggleError}
        </p>
      )}

      <div className={`tools-layout${selected ? " has-panel" : ""}`}>
        <nav className="tool-rail" aria-label="Tool filters">
          {railButton(
            "all",
            "All tools",
            <LayoutGrid aria-hidden="true" />,
            searched.length,
          )}
          {attention === 0
            ? null
            : railButton(
                "attention",
                "Needs attention",
                <AlertTriangle aria-hidden="true" />,
                attention,
                "tool-rail__item--attention",
              )}
          <h2 className="tool-rail__heading">Type</h2>
          {SECTIONS.map((section) =>
            railButton(
              section.kind,
              section.label,
              <KindIcon kind={section.kind} />,
              count((tool) => tool.kind === section.kind),
            ),
          )}
          <h2 className="tool-rail__heading">Harness</h2>
          {HARNESS_ORDER.map((harness) =>
            railButton(
              `harness:${harness}`,
              HARNESS_NAMES[harness],
              <HarnessMark harness={harness} />,
              count((tool) => harnessesOf(tool).has(harness)),
            ),
          )}
          <h2 className="tool-rail__heading">Coverage</h2>
          {railButton(
            "gaps",
            "Not everywhere",
            <Plus aria-hidden="true" />,
            count(hasGap),
          )}
        </nav>

        <section className="tool-list" aria-label="Agent tools">
          <p className="sr-only" role="status">
            {visible.length} {visible.length === 1 ? "tool" : "tools"}
          </p>
          {visible.length === 0 ? (
            <EmptyState
              compact
              title={
                data.items.length === 0
                  ? "No agent tools found"
                  : "No tools match"
              }
              description={
                data.items.length === 0
                  ? "Install a skill or MCP server in your agent, then rescan."
                  : "Change the search or pick another filter."
              }
            />
          ) : (
            <table className="tool-table">
              <colgroup>
                <col />
                {HARNESS_ORDER.map((harness) => (
                  <col key={harness} className="tool-table__harness-col" />
                ))}
              </colgroup>
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  {HARNESS_ORDER.map((harness) => (
                    <th
                      scope="col"
                      key={harness}
                      className="tool-table__harness"
                    >
                      <span>
                        <HarnessMark harness={harness} />
                        <span className="tool-table__harness-name">
                          {HARNESS_NAMES[harness]}
                        </span>
                      </span>
                    </th>
                  ))}
                </tr>
              </thead>
              {SECTIONS.map((section) => {
                const tools = visible.filter(
                  (tool) => tool.kind === section.kind,
                );
                if (tools.length === 0) return null;
                return (
                  <tbody key={section.kind}>
                    <tr className="tool-table__group">
                      <th scope="colgroup" colSpan={1 + HARNESS_ORDER.length}>
                        {section.label}
                        <span>{tools.length}</span>
                      </th>
                    </tr>
                    {tools.map((tool) => (
                      <ToolRow
                        key={tool.key}
                        tool={tool}
                        check={worstCheck(
                          tool.items.map((item) => checks.get(item.id)),
                        )}
                        selected={tool.key === selected?.key}
                        buttonRef={(button) => {
                          if (button === null) {
                            rowButtons.current.delete(tool.key);
                          } else rowButtons.current.set(tool.key, button);
                        }}
                        toggleBusy={toggling.has(tool.key)}
                        onToggle={(on) => void toggle(tool.key, tool.items, on)}
                        onSelect={() => open(tool)}
                        onInstall={(harness) => open(tool, harness)}
                      />
                    ))}
                  </tbody>
                );
              })}
            </table>
          )}
        </section>

        {selected === null || selectedItem === null ? null : (
          <InventoryManager
            key={selectedItem.id}
            item={selectedItem}
            installations={selected.items}
            inventory={data}
            installRequest={installRequest}
            leaveGuard={leaveGuard}
            onSelect={(item) => select(selected, item)}
            toggleBusy={toggling.has(selected.key)}
            onToggle={(item, on) => void toggle(selected.key, [item], on)}
            check={checks.get(selectedItem.id)}
            checking={checking !== null}
            onCheck={() => void check(selectedItem.id)}
            onClose={() => {
              rowButtons.current.get(selected.key)?.focus();
              setSelectedKey(null);
              setInstallRequest(null);
            }}
            onComplete={complete}
          />
        )}
      </div>
    </div>
  );
}

function ToolRow({
  tool,
  check,
  selected,
  buttonRef,
  toggleBusy,
  onToggle,
  onSelect,
  onInstall,
}: {
  readonly tool: Tool;
  readonly check: McpCheck | undefined;
  readonly selected: boolean;
  readonly buttonRef: (button: HTMLButtonElement | null) => void;
  readonly toggleBusy: boolean;
  readonly onToggle: (on: boolean) => void;
  readonly onSelect: () => void;
  readonly onInstall: (harness: Harness) => void;
}) {
  const descriptionId = useId();
  const installed = harnessesOf(tool);
  const first = tool.items[0]!;
  const unusual = tool.items.find(unusualState);
  const switches = tool.items.filter(switchable);
  const on = switches.some((item) => item.state !== "disabled");
  const scopes = [...new Set(tool.items.map((item) => item.scope))].filter(
    (scope) => scope !== "user",
  );
  return (
    <tr
      className="tool-row"
      aria-selected={selected}
      onClick={(event) => {
        if ((event.target as HTMLElement).closest("button, label")) return;
        onSelect();
      }}
    >
      <td>
        <button
          type="button"
          ref={buttonRef}
          className="tool-row__name"
          aria-label={tool.name}
          aria-describedby={descriptionId}
          aria-current={selected ? "true" : undefined}
          onClick={onSelect}
        >
          <span
            className={`tool-row__icon tool-row__icon--${tool.kind}`}
            role="img"
            aria-label={KIND_LABEL[tool.kind]}
          >
            <KindIcon kind={tool.kind} />
          </span>
          <span className="tool-row__text">
            <span className="tool-row__title">
              <strong>{tool.name}</strong>
              {scopes.map((scope) => (
                <span key={scope} className="tool-row__scope">
                  {scope}
                </span>
              ))}
              {first.managedByCutokyo ? (
                <span className="tool-row__owned">Cutokyo</span>
              ) : null}
              {unusual === undefined ? null : (
                <span className={`quiet-badge quiet-badge--${unusual.state}`}>
                  {unusual.state}
                </span>
              )}
              {check === undefined ? null : <McpStatusBadge check={check} />}
            </span>
            <span className="tool-row__description" id={descriptionId}>
              {first.description}
            </span>
          </span>
        </button>
        {switches.length === 0 ? null : (
          <label className="switch-control tool-row__switch">
            <span className="sr-only">{on ? "On" : "Off"}</span>
            <input
              type="checkbox"
              role="switch"
              aria-label={`${tool.name} enabled`}
              checked={on}
              disabled={toggleBusy}
              onChange={() => onToggle(!on)}
            />
          </label>
        )}
      </td>
      {HARNESS_ORDER.map((harness) => (
        <td key={harness} className="tool-row__cell">
          {installed.has(harness) ? (
            offIn(tool, harness) ? (
              <span
                className={`tool-dot tool-dot--off tool-dot--${harness}`}
                role="img"
                aria-label={`Turned off in ${HARNESS_NAMES[harness]}`}
              />
            ) : (
              <span
                className={`tool-dot tool-dot--${harness}`}
                role="img"
                aria-label={`Installed in ${HARNESS_NAMES[harness]}`}
              />
            )
          ) : portable(tool) ? (
            <button
              type="button"
              className="tool-row__install"
              aria-label={`Install ${tool.name} in ${HARNESS_NAMES[harness]}`}
              title={`Install in ${HARNESS_NAMES[harness]}`}
              onClick={() => onInstall(harness)}
            >
              <Plus aria-hidden="true" />
            </button>
          ) : (
            <span
              className="tool-row__none"
              role="img"
              aria-label={`Not available in ${HARNESS_NAMES[harness]}`}
            />
          )}
        </td>
      ))}
    </tr>
  );
}
