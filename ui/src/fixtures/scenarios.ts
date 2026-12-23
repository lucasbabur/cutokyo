import type {
  Coverage,
  DashboardResponse,
  DesktopSettings,
  Harness,
  InventoryItem,
  ProxyStatus,
  HealthResponse,
  InventoryResponse,
  OnboardingResponse,
  Provenance,
  SessionRecord,
  SetupMetrics,
  ToolCallSample,
} from "../contracts.js";

export const FIXTURE_NOW = "2026-09-19T16:42:00Z";

const completeCoverage: Coverage = {
  state: "complete",
  scope: "Synthetic native event and local state fixture",
  gaps: [],
};

const partialCoverage: Coverage = {
  state: "partial",
  scope: "Synthetic native session metadata",
  gaps: ["Tool results before native history page 2 were not exposed"],
};

const unavailableCoverage: Coverage = {
  state: "unavailable",
  scope: "Provider-bound request context",
  gaps: ["Proxy capture is disabled"],
};

function provenance(
  harness: "claude_code" | "codex" | "opencode",
  channel = "hook_or_plugin",
  coverage: Coverage = completeCoverage,
): Provenance {
  return {
    channel,
    sourceTier:
      channel === "hook_or_plugin" ? 1 : channel === "open_telemetry" ? 3 : 5,
    capturedAt: FIXTURE_NOW,
    parserVersion: "fixture-parser-1",
    confidence: coverage.state === "partial" ? "estimated" : "observed",
    coverage,
    observationIds: [`obs:${harness}:73A9`],
  };
}

function usage(
  harness: "claude_code" | "codex" | "opencode",
  nativeUsageKey: string,
  inputTokens: number,
  outputTokens: number,
  cacheReadTokens: number | null,
) {
  return {
    nativeUsageKey,
    harness,
    model:
      harness === "claude_code"
        ? "claude-sonnet-4-5"
        : harness === "codex"
          ? "gpt-5-codex"
          : "provider-model-unreported",
    requests: 1,
    inputTokens,
    outputTokens,
    cacheReadTokens,
    cacheWriteTokens: null,
    providerCostMicros: null,
    billingBasis:
      harness === "opencode"
        ? ("subscription" as const)
        : ("token_price" as const),
    provenance: provenance(harness, "open_telemetry"),
  };
}

export const dashboardSessions: readonly SessionRecord[] = [
  {
    id: "session-claude-73A9",
    harness: "claude_code",
    matches: [],
    nativeSessionKey: "claude-tree-73A9",
    nativeResumeId: "claude-jev-73A9",
    title: "Reconcile usage capture",
    summary:
      "JEV exact resume needle 73A9 · reconciled native usage without proxy double counting.",
    project: "cutokyo-community",
    branch: "feature/observability",
    openedIn: "t3_code",
    startedAt: "2026-09-19T14:08:00Z",
    endedAt: "2026-09-19T14:46:00Z",
    state: "completed",
    tools: ["Read", "Bash"],
    skills: ["cutokyo-contract"],
    agents: ["desktop-builder"],
    usage: [
      usage("claude_code", "request-claude-73A9", 64_200, 16_800, 32_000),
    ],
    timeline: [
      {
        id: "timeline-c1",
        kind: "user",
        at: "2026-09-19T14:08:00Z",
        title: "Inspect reconciliation mismatch",
        body: "JEV exact resume needle 73A9. Compare native OTel usage with the overlapping proxy observation.",
        state: "succeeded",
        provenance: provenance("claude_code"),
      },
      {
        id: "timeline-c2",
        kind: "tool",
        at: "2026-09-19T14:11:20Z",
        title: "Read · usage projection",
        body: "Native request key request-claude-73A9 selected by source precedence.",
        state: "succeeded",
        provenance: provenance("claude_code"),
      },
      {
        id: "timeline-c3",
        kind: "assistant",
        at: "2026-09-19T14:46:00Z",
        title: "Reconciliation complete",
        body: "The proxy observation remains linked evidence and is not added twice.",
        state: "succeeded",
        provenance: provenance("claude_code", "open_telemetry"),
      },
    ],
    provenance: provenance("claude_code"),
  },
  {
    id: "session-codex-91B2",
    harness: "codex",
    matches: [],
    nativeSessionKey: "codex-session-tree-91B2",
    nativeResumeId: "thread-codex-91B2",
    title: "Verify migration boundaries",
    summary:
      "Checked schema downgrade refusal and retained an incomplete-history warning.",
    project: "cutokyo-community",
    branch: "feature/storage",
    openedIn: "terminal",
    startedAt: "2026-09-18T10:12:00Z",
    endedAt: "2026-09-18T11:03:00Z",
    state: "completed",
    tools: ["cargo test"],
    skills: [],
    agents: ["core-builder"],
    usage: [usage("codex", "request-codex-91B2", 78_000, 17_510, 0)],
    timeline: [
      {
        id: "timeline-x1",
        kind: "system",
        at: "2026-09-18T10:12:00Z",
        title: "History coverage is partial",
        body: "The app server reported another page but did not provide its cursor.",
        state: "unknown",
        provenance: provenance("codex", "local_api", partialCoverage),
      },
    ],
    provenance: provenance("codex", "local_api", partialCoverage),
  },
  {
    id: "session-opencode-42C7",
    harness: "opencode",
    matches: [],
    nativeSessionKey: "opencode-session-42C7",
    nativeResumeId: "opencode-session-42C7",
    title: "Trace plugin finalization",
    summary: "Observed the final tool result after the session idle event.",
    project: "fixture-plugin-lab",
    branch: "main",
    openedIn: null,
    startedAt: "2026-09-17T08:40:00Z",
    endedAt: "2026-09-17T09:05:00Z",
    state: "completed",
    tools: ["plugin.verify"],
    skills: ["protocol-check"],
    agents: [],
    usage: [usage("opencode", "request-opencode-42C7", 42_000, 8_500, null)],
    timeline: [
      {
        id: "timeline-o1",
        kind: "tool",
        at: "2026-09-17T09:04:58Z",
        title: "plugin.verify",
        body: "Final output received before projection completion.",
        state: "succeeded",
        provenance: provenance("opencode"),
      },
    ],
    provenance: provenance("opencode"),
  },
];

const deleteSession: SessionRecord = {
  ...dashboardSessions[1]!,
  id: "delete-me-73A9",
  nativeSessionKey: "delete-me-73A9",
  nativeResumeId: "thread-delete-me-73A9",
  title: "delete-me-73A9",
  startedAt: "2026-06-01T10:00:00Z",
  usage: [],
};

const keepSession: SessionRecord = {
  ...dashboardSessions[2]!,
  id: "keep-me-73A9",
  nativeSessionKey: "keep-me-73A9",
  nativeResumeId: "keep-me-73A9",
  title: "keep-me-73A9",
  startedAt: "2026-09-18T10:00:00Z",
  usage: [],
};

const baseOnboarding: OnboardingResponse = {
  meta: {
    freshness: "partial",
    notices: [
      "OpenCode is installed but its capture plugin is not configured.",
    ],
    generatedAt: FIXTURE_NOW,
  },
  complete: true,
  storageDisclosure:
    "History is stored in a SQLite database that only your user account can open. You can encrypt it in Data controls.",
  telemetryDisclosure:
    "Telemetry is off. Proxy capture is an optional egress path and remains disabled until you explicitly consent.",
  harnesses: [
    {
      harness: "claude_code",
      displayName: "Claude Code",
      capture: completeCoverage,
      inventory: completeCoverage,
      transcript: completeCoverage,
      resume: completeCoverage,
      source: "Native hooks + OpenTelemetry",
      lastSeenAt: "2026-09-19T14:46:00Z",
      actionable: null,
      captureReady: false,
    },
    {
      harness: "codex",
      displayName: "Codex",
      capture: partialCoverage,
      inventory: completeCoverage,
      transcript: partialCoverage,
      resume: completeCoverage,
      source: "App server + local state",
      lastSeenAt: "2026-09-18T11:03:00Z",
      actionable: "Refresh app-server history to attempt the missing page.",
      captureReady: false,
    },
    {
      harness: "opencode",
      displayName: "OpenCode",
      capture: {
        state: "disabled",
        scope: "OpenCode plugin events",
        gaps: ["Capture plugin is not installed"],
      },
      inventory: completeCoverage,
      transcript: unavailableCoverage,
      resume: completeCoverage,
      source: "Server API (inventory only)",
      lastSeenAt: "2026-09-17T09:05:00Z",
      actionable: "Install the Cutokyo OpenCode capture plugin.",
      captureReady: false,
    },
  ],
};

const baseDashboard: DashboardResponse = {
  meta: {
    freshness: "partial",
    notices: [
      "Codex history is partial; totals include only attributable observed usage.",
    ],
    generatedAt: FIXTURE_NOW,
  },
  harnesses: dashboardSessions.map(({ harness, usage }) => ({
    harness,
    sessions: 1,
    models: usage,
  })),
  quotas: [
    {
      name: "Claude 5-hour window",
      limit: 200,
      used: 128,
      remaining: 72,
      resetsAt: "2026-09-19T19:00:00Z",
      confidence: "estimated",
      label:
        "Learned ceiling from local headers; not an authoritative account quota.",
      provenance: {
        ...provenance("claude_code", "local_state"),
        confidence: "estimated",
      },
    },
    {
      name: "Codex account quota",
      limit: null,
      used: null,
      remaining: null,
      resetsAt: null,
      confidence: "unknown",
      label: "The current source does not expose a quota. Unknown is not zero.",
      provenance: {
        ...provenance("codex", "local_api", unavailableCoverage),
        confidence: "unknown",
      },
    },
  ],
  contextBreakdown: null,
  conflicts: [
    {
      fact: "request-claude-73A9 token usage",
      winner: "OpenTelemetry · source tier 3",
      ignored: "Consented proxy observation · source tier 8",
      reason:
        "Both observations carry the same native request key, so the lower-priority source remains evidence but is not added again.",
    },
  ],
  conflictCount: 1,
};

const baseInventory: InventoryResponse = {
  meta: {
    freshness: "partial",
    notices: [
      "One project plugin has incomplete runtime evidence. Its native configuration can still be managed.",
    ],
    generatedAt: FIXTURE_NOW,
  },
  brokerState: "degraded",
  searchMcpEnabled: true,
  items: [
    {
      id: "mcp-docs-73A9",
      kind: "mcp",
      name: "docs-73A9",
      harnesses: ["claude_code"],
      scope: "user",
      origin: "Claude Code user MCP configuration",
      state: "configured",
      managedByCutokyo: false,
      description:
        "Documentation tools configured in Claude Code. Install a copy for another harness.",
      provenance: provenance("claude_code", "local_state"),
    },
    {
      id: "mcp-cutokyo-search",
      kind: "mcp",
      name: "Cutokyo search MCP",
      harnesses: ["claude_code", "codex", "opencode"],
      scope: "managed",
      origin: "Cutokyo read-only agent surface",
      state: "enabled",
      managedByCutokyo: true,
      description:
        "Read-only session and coverage search. It never injects context automatically.",
      provenance: provenance("claude_code", "local_state"),
    },
    {
      id: "plugin-fixture-73A9",
      kind: "plugin",
      name: "fixture-processor-73A9",
      harnesses: ["claude_code"],
      scope: "project",
      origin: "Project plugin manifest · synthetic fixture",
      state: "enabled",
      managedByCutokyo: false,
      description:
        "Protocol v1 processor with transcript access denied and network access denied.",
      provenance: provenance("claude_code", "local_state"),
    },
    {
      id: "plugin-stale",
      kind: "plugin",
      name: "release-notes-indexer",
      harnesses: ["opencode"],
      scope: "project",
      origin: "Project plugin manifest",
      state: "degraded",
      managedByCutokyo: false,
      description:
        "Handshake timed out. Other plugins and MCP routes continue independently.",
      provenance: provenance("opencode", "local_state", partialCoverage),
    },
    {
      id: "hook-session-start",
      kind: "hook",
      name: "Cutokyo SessionStart",
      harnesses: ["claude_code"],
      scope: "user",
      origin: "Claude Code user settings · Cutokyo-owned entry",
      state: "enabled",
      managedByCutokyo: true,
      description: "Atomic spool capture; the hook never opens SQLite.",
      provenance: provenance("claude_code", "local_state"),
    },
    {
      id: "instruction-project",
      kind: "instruction",
      name: "AGENTS.md",
      harnesses: ["codex", "opencode"],
      scope: "project",
      origin: "Project/AGENTS.md",
      state: "installed",
      managedByCutokyo: false,
      description: "Shared project instructions for Codex and OpenCode.",
      provenance: provenance("codex", "local_state"),
    },
    {
      id: "hook-user-check",
      kind: "hook",
      name: "PreToolUse project check",
      harnesses: ["claude_code"],
      scope: "project",
      origin: "Project/.claude/settings.json",
      state: "configured",
      managedByCutokyo: false,
      description: "Run a local check before selected tool calls.",
      provenance: provenance("claude_code", "local_state"),
    },
    {
      id: "skill-protocol-check",
      kind: "skill",
      name: "protocol-check",
      harnesses: ["opencode"],
      scope: "project",
      origin: "Project skills directory",
      state: "enabled",
      managedByCutokyo: false,
      description: "User-owned skill discovered from harness configuration.",
      provenance: provenance("opencode", "local_state"),
    },
  ],
};

const baseProxy: ProxyStatus = {
  meta: {
    freshness: "partial",
    notices: [
      "This desktop build has no provider-proxy listener. Native capture configuration is unaffected; live capture remains unknown until evidence arrives. No proxy was started.",
    ],
    generatedAt: FIXTURE_NOW,
  },
  proxyEnabled: false,
  proxyStatus: "unavailable",
  detail:
    "Proxy capture is unavailable: this desktop build has no provider-proxy listener. Native capture configuration is unaffected; live capture remains unknown until evidence arrives. No proxy was started.",
  contextBreakdownAvailable: false,
};

const healthyDimensions = [
  "health_persistence",
  "quarantine",
  "spool_cap",
  "spool_drain",
  "writer_lock",
  "schema",
  "derive",
  "integrity",
  "rebuild",
  "backup",
  "restore",
].map((id) => ({
  id,
  name: id.replaceAll("_", " "),
  state: "healthy" as const,
  detail:
    id === "integrity"
      ? "Last integrity check: ok"
      : "Current operation is healthy.",
  actionLabel: null,
  lastSuccessAt: FIXTURE_NOW,
  lastFailureAt: null,
  failureCategory: null,
}));

const baseHealth: HealthResponse = {
  meta: { freshness: "complete", notices: [], generatedAt: FIXTURE_NOW },
  dimensions: healthyDimensions,
  currentQuarantineCount: 0,
  lifetimeQuarantineCount: 2,
  firstAffectedObservationId: null,
  drainPendingCount: 0,
  drainPendingBytes: 0,
  drainLagSeconds: 0,
  spoolCapReason: null,
  writerOwner: "desktop · pid 7319",
  schemaVersion: 2,
  deriveVersion: 1,
  lastIntegrityResult: "ok",
};

const degradedHealth: HealthResponse = {
  ...baseHealth,
  meta: {
    freshness: "degraded",
    notices: ["Writer lock and quarantine require separate recovery actions."],
    generatedAt: FIXTURE_NOW,
  },
  dimensions: healthyDimensions.map((dimension) =>
    dimension.id === "writer_lock"
      ? {
          ...dimension,
          state: "degraded" as const,
          detail:
            "The prior CLI owner released the lock, but desktop has not retried acquisition.",
          actionLabel: "Retry writer lock",
          lastFailureAt: "2026-09-19T16:40:00Z",
          failureCategory: "lock_contended",
        }
      : dimension.id === "quarantine"
        ? {
            ...dimension,
            state: "degraded" as const,
            detail:
              "One malformed spool entry is durably quarantined and capture continues.",
            actionLabel: "Open quarantine guidance",
            lastFailureAt: "2026-09-19T16:39:00Z",
            failureCategory: "invalid_contract",
          }
        : dimension,
  ),
  currentQuarantineCount: 1,
  lifetimeQuarantineCount: 7,
  firstAffectedObservationId: "spool:malformed-73A9",
  drainPendingCount: 3,
  drainPendingBytes: 8_192,
  drainLagSeconds: 94,
  writerOwner: "cli · pid 7301 (released)",
};

const baseSettings: DesktopSettings = {
  proxy_enabled: false,
  search_mcp_enabled: true,
  retention_days: null,
  claude_mcp_config: null,
  updater_choice: "notify",
  crash_reports_enabled: false,
  appearance: "system",
};

interface FixtureToolCall {
  readonly toolName: string;
  readonly sample: ToolCallSample;
}

/** Deterministic calls spread over the fixture sessions, newest first. */
function fixtureToolCalls(): FixtureToolCall[] {
  const plans: readonly {
    readonly tool: string;
    readonly session: number;
    readonly count: number;
    readonly failEvery: number;
    readonly input: (index: number) => unknown;
    readonly output: (index: number, failed: boolean) => unknown;
  }[] = [
    {
      tool: "Bash",
      session: 0,
      count: 40,
      failEvery: 7,
      input: (index) => ({
        command: index % 2 === 0 ? "cargo test --workspace" : "pnpm check",
        description: "Run checks",
      }),
      output: (index, failed) =>
        failed
          ? `error: test store::tool_calls::case_${index} failed\nexit code 101`
          : "test result: ok. 312 passed; 0 failed",
    },
    {
      tool: "Read",
      session: 0,
      count: 18,
      failEvery: 9,
      input: (index) => ({ file_path: `/repo/src/module_${index}.rs` }),
      output: (_index, failed) =>
        failed ? "File does not exist." : "//! Module documentation\n",
    },
    {
      tool: "shell",
      session: 1,
      count: 12,
      failEvery: 3,
      input: (index) => ({
        command: ["/bin/bash", "-lc", `rg needle crates/${index}`],
      }),
      output: (_index, failed) =>
        failed
          ? "rg: crates: No such file or directory"
          : "crates/a.rs:1:needle",
    },
    {
      tool: "mcp__cutokyo__cutokyo_sql_query",
      session: 2,
      count: 4,
      failEvery: 0,
      input: () => ({ sql: "SELECT tool_name, count(*) FROM tool_calls" }),
      output: () => ({
        columns: ["tool_name", "count(*)"],
        rows: [["Bash", 40]],
      }),
    },
  ];
  const calls: FixtureToolCall[] = [];
  for (const plan of plans) {
    const session = dashboardSessions[plan.session]!;
    for (let index = 0; index < plan.count; index += 1) {
      const failed = plan.failEvery > 0 && index % plan.failEvery === 1;
      const started =
        Date.parse(FIXTURE_NOW) - (index * 37 + plan.session) * 60_000;
      calls.push({
        toolName: plan.tool,
        sample: {
          id: `tool:${plan.tool}:${index}`,
          sessionId: session.id,
          sessionTitle: session.title,
          harness: session.harness,
          state: failed ? "failed" : "succeeded",
          startedAt: new Date(started).toISOString(),
          endedAt: new Date(started + 1_400 + index * 90).toISOString(),
          input: plan.input(index),
          output: plan.output(index, failed),
        },
      });
    }
  }
  return calls.sort((left, right) =>
    right.sample.startedAt.localeCompare(left.sample.startedAt),
  );
}

/** A warm-up curve with nothing recorded. */
const noWarmup = {
  warmupCalls: 0,
  warmupFailures: 0,
  settledCalls: 0,
  settledFailures: 0,
  firstUseCalls: 0,
  firstUseFailures: 0,
  laterUseCalls: 0,
  laterUseFailures: 0,
};

/** Setup metrics for a busy week, and the quieter week before it. */
export const fixtureSetupMetrics: {
  readonly current: SetupMetrics;
  readonly previous: SetupMetrics;
} = {
  current: {
    harnesses: [
      {
        harness: "claude_code",
        sessions: 46,
        finishedToolCalls: 5533,
        failedToolCalls: 156,
        blockedToolCalls: 0,
        outputErrorCalls: 0,
        warmup: noWarmup,
        humanMessages: 383,
        interrupts: 12,
        corrections: 10,
        compactions: 20,
        cacheInputTokens: 1_429_713_743,
        cacheReadTokens: 1_417_949_157,
        medianAutonomySeconds: 28,
        turnTime: {
          turnSeconds: 243_000,
          waitingSeconds: 174_960,
          commandSeconds: 58_320,
          pollingSeconds: 13_400,
          agentSeconds: 86_400,
          personSeconds: 18_000,
          otherToolSeconds: 7_100,
        },
        personWait: {
          waits: 212,
          medianSeconds: 144,
          seconds: 78_300,
          longWaits: 21,
        },
        fileReads: { reads: 1210, repeated: 206 },
        oneShotSessions: 0,
      },
      {
        harness: "codex",
        sessions: 9,
        finishedToolCalls: 412,
        failedToolCalls: 41,
        blockedToolCalls: 0,
        outputErrorCalls: 0,
        warmup: noWarmup,
        humanMessages: 37,
        interrupts: null,
        corrections: 2,
        compactions: null,
        cacheInputTokens: 31_200_000,
        cacheReadTokens: 29_900_000,
        medianAutonomySeconds: 194,
        turnTime: null,
        personWait: {
          waits: 18,
          medianSeconds: 240,
          seconds: 5_400,
          longWaits: 4,
        },
        fileReads: null,
        oneShotSessions: 0,
      },
    ],
    failureKinds: [
      {
        kind: "missing_file",
        failures: 9,
        toolName: "Bash",
        example: "ls: cannot access 'build': No such file or directory",
      },
    ],
    heaviestSessions: [
      {
        sessionId: "session:fixture-heavy",
        harness: "claude_code",
        title: "Overnight fleet run",
        project: "cutokyo-community",
        inputTokens: 438_814_786,
        outputTokens: 986_261,
        finishedToolCalls: 53,
      },
    ],
    repeatFailures: [
      { program: "herdr-progress", toolName: "Bash", failures: 21 },
      { program: "bun", toolName: "Bash", failures: 14 },
      { program: "rg", toolName: "shell", failures: 6 },
    ],
    slowPrograms: [
      {
        program: "cargo",
        toolName: "Bash",
        calls: 82,
        seconds: 21_600,
        longestSeconds: 498,
      },
      {
        program: "python3",
        toolName: "Bash",
        calls: 1204,
        seconds: 14_700,
        longestSeconds: 600,
      },
      {
        program: "uv",
        toolName: "Bash",
        calls: 391,
        seconds: 5460,
        longestSeconds: 312,
      },
    ],
    mcpServers: [
      {
        server: "agent-screen",
        calls: 399,
        failed: 2,
        lastSucceededAt: "2026-09-19T13:42:00.000Z",
        failuresSince: 0,
      },
      {
        server: "ephra-tools",
        calls: 177,
        failed: 25,
        lastSucceededAt: "2026-09-18T09:10:00.000Z",
        failuresSince: 3,
      },
      {
        server: "refero",
        calls: 16,
        failed: 0,
        lastSucceededAt: "2026-09-17T16:05:00.000Z",
        failuresSince: 0,
      },
    ],
    projects: [
      {
        project: "cutokyo-community",
        projectPath: null,
        sessions: 31,
        inputTokens: 1_107_922_166,
        outputTokens: 2_104_923,
        providerCostMicros: null,
        models: [
          {
            model: "claude-opus-5-5",
            requests: 5210,
            inputTokens: 1_107_922_166,
            cacheReadTokens: 1_080_000_000,
            cacheWriteTokens: 27_000_000,
            outputTokens: 2_104_923,
            providerCostMicros: null,
          },
        ],
        busySeconds: 201_600,
        personWaitSeconds: 61_200,
        warmup: noWarmup,
      },
      {
        project: "ephra",
        projectPath: null,
        sessions: 9,
        inputTokens: 137_288_907,
        outputTokens: 412_778,
        providerCostMicros: null,
        models: [
          {
            model: "claude-sonnet-5-5",
            requests: 790,
            inputTokens: 117_288_907,
            cacheReadTokens: 112_000_000,
            cacheWriteTokens: 5_000_000,
            outputTokens: 400_000,
            providerCostMicros: null,
          },
          {
            model: "unlisted-model",
            requests: 60,
            inputTokens: 20_000_000,
            cacheReadTokens: 0,
            cacheWriteTokens: 0,
            outputTokens: 12_778,
            providerCostMicros: null,
          },
        ],
        busySeconds: 41_400,
        personWaitSeconds: 17_100,
        warmup: noWarmup,
      },
      {
        project: null,
        projectPath: null,
        sessions: 4,
        inputTokens: 2_120_000,
        outputTokens: 18_400,
        providerCostMicros: null,
        models: [
          {
            model: "unlisted-model",
            requests: 20,
            inputTokens: 2_120_000,
            cacheReadTokens: 0,
            cacheWriteTokens: 0,
            outputTokens: 18_400,
            providerCostMicros: null,
          },
        ],
        busySeconds: null,
        personWaitSeconds: 0,
        warmup: noWarmup,
      },
    ],
    skillsUsed: { unslop: 30, "agent-browser": 6, "diagnosing-bugs": 3 },
  },
  previous: {
    harnesses: [
      {
        harness: "claude_code",
        sessions: 52,
        finishedToolCalls: 6120,
        failedToolCalls: 240,
        blockedToolCalls: 0,
        outputErrorCalls: 0,
        warmup: noWarmup,
        humanMessages: 410,
        interrupts: 19,
        corrections: 14,
        compactions: 31,
        cacheInputTokens: 1_600_000_000,
        cacheReadTokens: 1_520_000_000,
        medianAutonomySeconds: 22,
        turnTime: {
          turnSeconds: 200_000,
          waitingSeconds: 120_000,
          commandSeconds: 40_000,
          pollingSeconds: 9_000,
          agentSeconds: 60_000,
          personSeconds: 12_000,
          otherToolSeconds: 5_000,
        },
        personWait: {
          waits: 190,
          medianSeconds: 180,
          seconds: 81_000,
          longWaits: 25,
        },
        fileReads: { reads: 1000, repeated: 200 },
        oneShotSessions: 0,
      },
      {
        harness: "codex",
        sessions: 6,
        finishedToolCalls: 300,
        failedToolCalls: 36,
        blockedToolCalls: 0,
        outputErrorCalls: 0,
        warmup: noWarmup,
        humanMessages: 22,
        interrupts: null,
        corrections: 1,
        compactions: null,
        cacheInputTokens: 20_000_000,
        cacheReadTokens: 18_500_000,
        medianAutonomySeconds: 150,
        turnTime: null,
        personWait: {
          waits: 9,
          medianSeconds: 300,
          seconds: 3_600,
          longWaits: 2,
        },
        fileReads: null,
        oneShotSessions: 0,
      },
    ],
    repeatFailures: [],
    slowPrograms: [],
    failureKinds: [],
    heaviestSessions: [],
    mcpServers: [],
    projects: [],
    skillsUsed: {},
  },
};

export interface FixtureState {
  onboarding: OnboardingResponse;
  dashboard: DashboardResponse;
  sessions: SessionRecord[];
  toolCalls: FixtureToolCall[];
  inventory: InventoryResponse;
  proxy: ProxyStatus;
  health: HealthResponse;
  settings: DesktopSettings;
  resumeRequests: string[];
  bundleCreated: boolean;
  failAppearanceSave: boolean;
}

/** Inventory at the size of a real long-lived setup (~235 tools), for layout checks. */
function largeInventory(): InventoryResponse {
  const harnessSets: readonly (readonly Harness[])[] = [
    ["claude_code"],
    ["claude_code", "opencode"],
    ["codex"],
    ["opencode"],
    ["codex", "opencode"],
    ["claude_code", "codex", "opencode"],
  ];
  const topics = [
    "chrome-browser",
    "built-in-browser",
    "hyperframes-creative",
    "hyperframes-animation",
    "gitnexus-guide",
    "gitnexus-debugging",
    "gitnexus-refactoring",
    "sandbox-sdk",
    "refero-design",
    "dataviz",
    "pdf",
    "docx",
    "xlsx",
    "pptx",
    "skill-creator",
    "deep-research",
    "code-review",
    "diagnosing-bugs",
    "simplify",
    "security-review",
  ];
  const items: InventoryItem[] = [];
  for (let index = 0; index < 130; index += 1) {
    const topic = topics[index % topics.length]!;
    const name =
      index < topics.length
        ? topic
        : `${topic}-${Math.floor(index / topics.length)}`;
    items.push({
      id: `large-skill-${index}`,
      kind: "skill",
      name,
      harnesses: harnessSets[index % harnessSets.length]!,
      scope: index % 7 === 0 ? "project" : "user",
      origin: `~/.claude/skills/${name}/SKILL.md`,
      state: "installed",
      managedByCutokyo: false,
      description: `Read this skill before the first step that uses ${topic}. It covers loading the tools, the permissions each step needs, what to do when a page cannot be reached, and when to stop and ask the person before continuing.`,
      provenance: provenance("claude_code", "local_state"),
    });
  }
  for (let index = 0; index < 23; index += 1) {
    items.push({
      id: `large-mcp-${index}`,
      kind: "mcp",
      name:
        [
          "refero",
          "akb-memory",
          "headroom",
          "dataforseo",
          "higgsfield",
          "mobbin",
          "graphiti",
        ][index % 7]! + (index < 7 ? "" : `-${index}`),
      harnesses: harnessSets[(index + 2) % harnessSets.length]!,
      scope: "user",
      origin: "~/.claude.json › mcpServers",
      state: index === 0 ? "degraded" : "configured",
      managedByCutokyo: false,
      description: "Remote MCP server (http): api.example.dev",
      provenance: provenance("claude_code", "local_state"),
    });
  }
  const hooks: readonly (readonly [string, string])[] = [
    ["PostToolUse", "herdr-progress"],
    ["PostToolUse", "bash screenshot-seen-nudge.sh"],
    ["PostToolUse", "bash format-on-save.sh"],
    ["PreToolUse", "bash guard.sh"],
    ["PreToolUse", "grep-guard"],
    ["SessionStart", "herdr-progress"],
    ["SessionStart", "bash load-context.sh"],
    ["SessionEnd", "python3 summarize.py"],
    ["Stop", "bash memory-nudge.sh"],
    ["UserPromptSubmit", "herdr-progress"],
    ["WorktreeCreate", "bash worktree-setup.sh"],
    ["WorktreeRemove", "bash worktree-clean.sh"],
    ["Notification", "notify-send"],
    ["PreCompact", "bash save-state.sh"],
    ["SubagentStop", "herdr-progress"],
  ];
  hooks.forEach(([event, command], index) => {
    items.push({
      id: `large-hook-${index}`,
      kind: "hook",
      name: `${event} · ${command}`,
      harnesses: ["claude_code"],
      scope: "user",
      origin: "~/.claude/settings.json",
      state: "configured",
      managedByCutokyo: false,
      description: `Runs ${command}`,
      provenance: provenance("claude_code", "local_state"),
    });
  });
  for (let index = 0; index < 59; index += 1) {
    items.push({
      id: `large-plugin-${index}`,
      kind: "plugin",
      name: `plugin-${String(index).padStart(2, "0")}@marketplace`,
      harnesses: [index % 3 === 0 ? "opencode" : "claude_code"],
      scope: "user",
      origin: "~/.claude/settings.json › enabledPlugins",
      state: "enabled",
      managedByCutokyo: false,
      description: "Formats, lints and reviews code with marketplace commands.",
      provenance: provenance("claude_code", "local_state"),
    });
  }
  for (let index = 0; index < 8; index += 1) {
    items.push({
      id: `large-instruction-${index}`,
      kind: "instruction",
      name: index % 2 === 0 ? "CLAUDE.md" : "AGENTS.md",
      harnesses: [index % 2 === 0 ? "claude_code" : "codex"],
      scope: index < 2 ? "user" : "project",
      origin: `~/Developer/project-${index}/${index % 2 === 0 ? "CLAUDE.md" : "AGENTS.md"}`,
      state: "configured",
      managedByCutokyo: false,
      description: "Engineering defaults and writing rules for coding agents.",
      provenance: provenance("claude_code", "local_state"),
    });
  }
  return { ...structuredClone(baseInventory), items };
}

export function createScenario(caseName: string | null): FixtureState {
  let onboarding = structuredClone(baseOnboarding);
  let dashboard = structuredClone(baseDashboard);
  let sessions = structuredClone([...dashboardSessions]);
  let health = structuredClone(baseHealth);

  if (caseName === "onboarding-empty" || caseName === "empty-history") {
    sessions = [];
    dashboard = {
      ...dashboard,
      meta: {
        freshness: "complete",
        notices:
          caseName === "onboarding-empty"
            ? ["Setup is incomplete; no operator history has been read."]
            : [],
        generatedAt: FIXTURE_NOW,
      },
      harnesses: [],
      conflicts: [],
      conflictCount: 0,
    };
  }
  if (caseName === "onboarding-empty") {
    onboarding = {
      ...onboarding,
      complete: false,
      meta: { freshness: "complete", notices: [], generatedAt: FIXTURE_NOW },
    };
  }
  if (caseName === "search-pagination") {
    const base = dashboardSessions[0]!;
    sessions = Array.from({ length: 57 }, (_, index) => ({
      ...structuredClone(base),
      id: `session:search-page-${String(index).padStart(3, "0")}`,
      nativeSessionKey: `page-native-${index}`,
      nativeResumeId: `page-resume-${index}`,
      title: index === 0 ? "Archive needle" : `Archive work ${index}`,
      startedAt: new Date(
        Date.parse(FIXTURE_NOW) - (57 - index) * 60_000,
      ).toISOString(),
      updatedAt: FIXTURE_NOW,
      tools: index === 56 ? ["LateTool"] : ["Read"],
      skills: ["search-review"],
      agents: ["archive-agent"],
      timeline: [
        {
          ...base.timeline[0]!,
          id: `page-message-${index}`,
          body: "archive needle context",
        },
      ],
    }));
  }
  if (caseName === "retention-delete") {
    sessions = structuredClone([deleteSession, keepSession]);
  }
  if (caseName === "health-degraded") {
    health = structuredClone(degradedHealth);
  }

  return {
    onboarding,
    dashboard,
    sessions,
    toolCalls:
      caseName === "onboarding-empty" || caseName === "empty-history"
        ? []
        : fixtureToolCalls(),
    inventory:
      caseName === "large-inventory"
        ? largeInventory()
        : structuredClone(baseInventory),
    proxy: structuredClone(baseProxy),
    health,
    settings: {
      ...structuredClone(baseSettings),
      appearance:
        caseName === "appearance-dark" ||
        caseName === "appearance-dark-delayed" ||
        caseName === "appearance-conflict"
          ? "dark"
          : "system",
    },
    resumeRequests: [],
    bundleCreated: false,
    failAppearanceSave: caseName === "appearance-save-error",
  };
}
