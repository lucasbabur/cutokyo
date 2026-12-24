import type { SettingsPatch } from "./generated/settings.js";

export type Harness = "claude_code" | "codex" | "opencode" | "antigravity";

/** Display order of every supported harness. */
export const HARNESS_ORDER: readonly Harness[] = [
  "claude_code",
  "codex",
  "opencode",
  "antigravity",
];
type CoverageState =
  "complete" | "partial" | "disabled" | "unavailable" | "unknown_version";
type Confidence =
  "observed" | "estimated" | "user_declared" | "conflicting" | "unknown";
type RouteFreshness = "complete" | "partial" | "degraded";
type ItemState =
  "enabled" | "disabled" | "degraded" | "unknown" | "configured" | "installed";
export type InventoryKind = "mcp" | "skill" | "hook" | "plugin" | "instruction";
export type HealthState = "healthy" | "degraded" | "unknown";

export interface Coverage {
  readonly state: CoverageState;
  readonly scope: string;
  readonly gaps: readonly string[];
}

export interface Provenance {
  readonly channel: string;
  readonly sourceTier: number;
  readonly capturedAt: string;
  readonly parserVersion: string;
  readonly confidence: Confidence;
  readonly coverage: Coverage;
  /** May list only the first records; `observationCount` is the total. */
  readonly observationIds: readonly string[];
  readonly observationCount?: number;
}

export interface RouteMeta {
  readonly freshness: RouteFreshness;
  readonly notices: readonly string[];
  readonly generatedAt: string;
}

interface HarnessCoverage {
  readonly harness: Harness;
  readonly displayName: string;
  readonly capture: Coverage;
  readonly inventory: Coverage;
  readonly transcript: Coverage;
  readonly resume: Coverage;
  readonly source: string;
  readonly lastSeenAt: string | null;
  readonly actionable: string | null;
}

export interface BootstrapResponse {
  readonly appVersion: string;
  readonly onboardingComplete: boolean;
  readonly localOnly: boolean;
  readonly proxyActive: boolean;
  readonly analysisEgressEnabled: boolean;
  readonly writerMode: "owner" | "read_only" | "unavailable";
  readonly startupNotice: string | null;
  readonly routeHint: RoutePath;
}

export interface OnboardingResponse {
  readonly meta: RouteMeta;
  readonly complete: boolean;
  readonly storageDisclosure: string;
  readonly telemetryDisclosure: string;
  readonly harnesses: readonly OnboardingHarness[];
}

interface OnboardingHarness extends HarnessCoverage {
  /** The harness config already holds verified Cutokyo capture. */
  readonly captureReady: boolean;
}

export type CaptureSetupOperation = "install" | "recover" | "uninstall";

export interface CaptureSetupPreview {
  readonly previewToken: string;
  readonly harness: Harness;
  readonly operation: CaptureSetupOperation;
  readonly version: string;
  readonly targets: readonly string[];
  readonly actions: readonly string[];
  readonly issues: readonly string[];
  readonly verified: boolean;
  readonly recoveryPending: boolean;
  readonly disclosure: string;
}

export interface CaptureSetupReceipt {
  readonly harness: Harness;
  readonly operation: CaptureSetupOperation;
  readonly changed: boolean;
  readonly verified: boolean;
  readonly issues: readonly string[];
  readonly message: string;
}

export interface CompleteOnboardingRequest {
  readonly mode: "install" | "browse";
  readonly harnesses: readonly Harness[];
  readonly acknowledgedPlaintextStorage: boolean;
  readonly proxyEnabled: false;
  readonly analysisEgressEnabled: false;
}

interface UsageRecord {
  readonly nativeUsageKey: string;
  readonly harness: Harness;
  readonly model: string | null;
  /** Requests summed here, all in the same list-price tier. */
  readonly requests: number;
  readonly inputTokens: number | null;
  readonly outputTokens: number | null;
  readonly cacheReadTokens: number | null;
  readonly cacheWriteTokens: number | null;
  readonly providerCostMicros: number | null;
  readonly billingBasis:
    | "provider_reported"
    | "token_price"
    | "subscription"
    | "included"
    | "user_declared"
    | "unknown";
  readonly provenance: Provenance;
}

interface TimelineEntry {
  readonly id: string;
  readonly kind: "user" | "assistant" | "tool" | "agent" | "system" | "unknown";
  readonly at: string;
  readonly title: string;
  readonly body: string | null;
  readonly state: "succeeded" | "failed" | "running" | "cancelled" | "unknown";
  readonly provenance: Provenance;
}

/** The app a session was started in. */
export type OpenedIn = "terminal" | "t3_code" | "claude_desktop";

export interface SessionRecord {
  readonly id: string;
  readonly harness: Harness;
  readonly nativeSessionKey: string;
  readonly nativeResumeId: string | null;
  readonly title: string | null;
  readonly summary: string | null;
  readonly matches: readonly SessionMatch[];
  readonly project: string | null;
  readonly branch: string | null;
  /** Null when the agent does not say. */
  readonly openedIn: OpenedIn | null;
  readonly startedAt: string;
  readonly endedAt: string | null;
  readonly state: "active" | "completed" | "interrupted" | "unknown";
  readonly tools: readonly string[];
  readonly skills: readonly string[];
  readonly agents: readonly string[];
  readonly usage: readonly UsageRecord[];
  readonly timeline: readonly TimelineEntry[];
  readonly provenance: Provenance;
}

export type ToolCallDateRange = "all" | "today" | "7d" | "30d" | "90d";

export interface ToolCallFilters {
  readonly harness: Harness | "all";
  readonly dateRange: ToolCallDateRange;
  /** Local calendar midnight for Today, supplied by the command client. */
  readonly todayStart: string | null;
}

export interface ToolCallStat {
  readonly toolName: string;
  readonly harnesses: readonly Harness[];
  readonly total: number;
  readonly succeeded: number;
  readonly failed: number;
  /** Running, cancelled or unknown calls. */
  readonly other: number;
  readonly lastCalledAt: string;
}

export interface ToolCallStatsResponse {
  readonly meta: RouteMeta;
  readonly tools: readonly ToolCallStat[];
}

export type ToolCallOutcome = "all" | "succeeded" | "failed";

export interface ToolCallSampleRequest {
  readonly toolName: string;
  readonly outcome: ToolCallOutcome;
  readonly filters: ToolCallFilters;
  readonly offset: number;
  readonly limit: number;
}

export interface ToolCallSample {
  readonly id: string;
  readonly sessionId: string;
  readonly sessionTitle: string | null;
  readonly harness: Harness;
  readonly state: "succeeded" | "failed" | "running" | "cancelled" | "unknown";
  readonly startedAt: string;
  readonly endedAt: string | null;
  /** Native JSON exactly as stored; null when the harness did not expose it. */
  readonly input: unknown;
  readonly output: unknown;
}

export interface ToolCallSamplesResponse {
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  readonly hasMore: boolean;
  readonly samples: readonly ToolCallSample[];
}

export interface HarnessMetrics {
  readonly harness: Harness;
  readonly sessions: number;
  /** Sessions with at most one user message and no tool calls (headless one-shots). */
  readonly oneShotSessions: number;
  readonly finishedToolCalls: number;
  readonly failedToolCalls: number;
  /** Failed calls a rule, hook, the person or worktree isolation refused. */
  readonly blockedToolCalls: number;
  /** Shell calls that succeeded but printed a clear error. */
  readonly outputErrorCalls: number;
  readonly warmup: WarmupCurve;
  readonly humanMessages: number;
  /** Null when the harness does not record interrupts. */
  readonly interrupts: number | null;
  readonly corrections: number;
  /** Null when the harness does not record compactions. */
  readonly compactions: number | null;
  /** Total input of the requests that reported cache reads. */
  readonly cacheInputTokens: number | null;
  readonly cacheReadTokens: number | null;
  readonly medianAutonomySeconds: number | null;
  /** Null when the harness does not record when turns end. */
  readonly turnTime: TurnTime | null;
  readonly personWait: PersonWait;
  /** Null when the harness has no file-reading tool. */
  readonly fileReads: FileReads | null;
}

/** Waits from an agent's last activity to the person's next message. */
interface PersonWait {
  /** Waits of at most an hour. */
  readonly waits: number;
  readonly medianSeconds: number | null;
  readonly seconds: number;
  /** Waits over an hour, left out of the other fields. */
  readonly longWaits: number;
}

interface FileReads {
  readonly reads: number;
  /** Reads of a file part already read in the session and not edited since. */
  readonly repeated: number;
}

/** Seconds of finished turns by what the agent waited for; kinds can overlap. */
export interface TurnTime {
  readonly turnSeconds: number;
  /** Time with any tool call open; the rest is the model working. */
  readonly waitingSeconds: number;
  readonly commandSeconds: number;
  /** Shell commands that sleep or watch until something else finishes. */
  readonly pollingSeconds: number;
  readonly agentSeconds: number;
  readonly personSeconds: number;
  readonly otherToolSeconds: number;
}

interface SlowProgram {
  readonly program: string;
  readonly toolName: string;
  readonly calls: number;
  readonly seconds: number;
  readonly longestSeconds: number;
}

interface RepeatFailure {
  readonly program: string;
  readonly toolName: string;
  readonly failures: number;
}

/** Agent failures in each session's first ten calls and on a program's first run. */
interface WarmupCurve {
  readonly warmupCalls: number;
  readonly warmupFailures: number;
  readonly settledCalls: number;
  readonly settledFailures: number;
  readonly firstUseCalls: number;
  readonly firstUseFailures: number;
  readonly laterUseCalls: number;
  readonly laterUseFailures: number;
}

interface FailureKind {
  readonly kind: string;
  readonly failures: number;
  readonly toolName: string;
  /** Start of the first failure's output, secrets redacted. */
  readonly example: string | null;
}

interface SessionUsage {
  readonly sessionId: string;
  readonly harness: Harness;
  readonly title: string | null;
  readonly project: string | null;
  readonly inputTokens: number;
  readonly outputTokens: number;
  readonly finishedToolCalls: number;
}

interface McpServerMetrics {
  readonly server: string;
  readonly calls: number;
  readonly failed: number;
  /** Null when no call succeeded. */
  readonly lastSucceededAt: string | null;
  /** Failed calls after the last success, refusals excluded. */
  readonly failuresSince: number;
}

interface ProjectUsage {
  readonly project: string | null;
  /** Folder of the project; it tells apart projects that share a name. */
  readonly projectPath: string | null;
  readonly sessions: number;
  readonly inputTokens: number;
  readonly outputTokens: number;
  readonly providerCostMicros: number | null;
  readonly models: readonly ModelTokens[];
  /** Length of finished turns; null when no turn end is recorded. */
  readonly busySeconds: number | null;
  readonly personWaitSeconds: number;
  readonly warmup: WarmupCurve;
}

/** Tokens one model used in requests of the same list-price tier. */
export interface ModelTokens {
  readonly model: string | null;
  readonly requests: number;
  readonly inputTokens: number | null;
  readonly cacheReadTokens: number | null;
  readonly cacheWriteTokens: number | null;
  readonly outputTokens: number | null;
  readonly providerCostMicros: number | null;
}

export interface SetupMetrics {
  readonly harnesses: readonly HarnessMetrics[];
  readonly repeatFailures: readonly RepeatFailure[];
  readonly slowPrograms: readonly SlowProgram[];
  readonly failureKinds: readonly FailureKind[];
  readonly heaviestSessions: readonly SessionUsage[];
  readonly mcpServers: readonly McpServerMetrics[];
  readonly projects: readonly ProjectUsage[];
  readonly skillsUsed: Readonly<Record<string, number>>;
}

export interface SetupMetricsResponse {
  readonly meta: RouteMeta;
  readonly current: SetupMetrics;
  /** The equal-length window before the current one; null for Any time. */
  readonly previous: SetupMetrics | null;
  /** Null when the installed inventory could not be read. */
  readonly unusedSkills: readonly string[] | null;
  readonly unusedMcpServers: readonly string[] | null;
  /** How many enabled names the unused ones were picked from. */
  readonly installedSkills: number | null;
  readonly installedMcpServers: number | null;
}

export interface QuotaFact {
  readonly name: string;
  readonly limit: number | null;
  readonly used: number | null;
  readonly remaining: number | null;
  readonly resetsAt: string | null;
  readonly confidence: Confidence;
  readonly label: string;
  readonly provenance: Provenance;
}

interface SourceConflict {
  readonly fact: string;
  readonly winner: string;
  readonly ignored: string;
  readonly reason: string;
}

/** What every stored session of one harness used. */
export interface HarnessUsage {
  readonly harness: Harness;
  readonly sessions: number;
  /** Empty when no session reported usage. */
  readonly models: readonly ModelTokens[];
}

export interface DashboardResponse {
  readonly meta: RouteMeta;
  readonly harnesses: readonly HarnessUsage[];
  readonly quotas: readonly QuotaFact[];
  readonly contextBreakdown: {
    readonly instructionsTokens: number | null;
    readonly userTokens: number | null;
    readonly assistantTokens: number | null;
    readonly toolTokens: number | null;
    readonly cacheTokens: number | null;
    readonly remainingTokens: number | null;
    readonly provenance: Provenance;
  } | null;
  /** The newest ones; `conflictCount` counts them all. */
  readonly conflicts: readonly SourceConflict[];
  readonly conflictCount: number;
}

export interface SessionMatch {
  readonly source: "title" | "project" | "branch" | "native_id" | "transcript";
  /** Bounded plain text, never HTML. */
  readonly text: string;
  readonly terms: readonly string[];
}

export interface SessionFilters {
  readonly text: string;
  readonly queryMode: "terms" | "phrase";
  readonly sort: "relevance" | "newest";
  readonly offset: number;
  readonly limit: number;
  /** Local calendar midnight for Today, supplied by the command client. */
  readonly todayStart: string | null;
  readonly harness: Harness | "all";
  readonly project: string;
  readonly branch: string;
  readonly openedIn: OpenedIn | "";
  readonly dateRange: "all" | "today" | "7d" | "30d" | "90d";
  readonly tool: string;
  readonly skill: string;
  readonly agent: string;
}

export interface SessionSearchResponse {
  readonly meta: RouteMeta;
  readonly sessions: readonly SessionRecord[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  readonly hasMore: boolean;
  readonly availableProjects: readonly string[];
  readonly availableBranches: readonly string[];
  readonly availableTools: readonly string[];
  readonly availableSkills: readonly string[];
  readonly availableAgents: readonly string[];
}

export interface ResumePreview {
  readonly sessionId: string;
  readonly harness: Harness;
  readonly harnessName: string;
  readonly nativeResumeId: string;
  readonly commandDescription: string;
  readonly projectDirectory: string | null;
  readonly projectContextKnown: boolean;
  readonly canResume: boolean;
  readonly unavailableReason: string | null;
}

export interface ActionReceipt {
  /** Whether the requested action completed; warning severity does not decide this. */
  readonly ok: boolean;
  readonly message: string;
  /** Acknowledged native resume warns that session activation remains unconfirmed. */
  readonly status: "success" | "warning" | "cancelled" | "unavailable";
}

export interface DeletionPreview {
  readonly previewToken: string;
  readonly sessionIds: readonly string[];
  readonly sessionTitles: readonly string[];
  readonly rawObservations: number;
  readonly messages: number;
  readonly summaries: number;
  readonly ftsRows: number;
  readonly disclosure: string;
}

export interface SessionDeletionPreview extends DeletionPreview {
  /** What the agent that recorded the session still keeps of it. */
  readonly agentCopy: {
    readonly harness: Harness;
    /** Everything that would be deleted, one readable line each. */
    readonly items: readonly string[];
    /** Why it cannot be deleted now. */
    readonly blocked: string | null;
    readonly disclosure: string;
  };
}

export interface DeletionReceipt {
  readonly sessions: number;
  readonly rawObservations: number;
  readonly messages: number;
  readonly summaries: number;
  readonly ftsRows: number;
  readonly disclosure: string;
}

export interface RetentionPreview extends DeletionPreview {
  readonly retentionDays: number;
  readonly cutoff: string;
}

export interface InventoryItem {
  readonly id: string;
  readonly kind: InventoryKind;
  readonly name: string;
  readonly harnesses: readonly Harness[];
  readonly scope: "user" | "project" | "managed";
  readonly origin: string;
  readonly state: ItemState;
  readonly managedByCutokyo: boolean;
  readonly description: string;
  /** Canonical directory behind a symlinked skill; null for ordinary sources. */
  readonly linkTarget?: string | null;
  readonly provenance: Provenance;
}

export interface InventoryResponse {
  readonly meta: RouteMeta;
  readonly items: readonly InventoryItem[];
  readonly brokerState: HealthState;
  readonly searchMcpEnabled: boolean;
}

export interface InventoryDocument {
  readonly itemId: string;
  readonly content: string;
  readonly format: "markdown" | "json" | "toml" | "text";
  readonly revision: string;
  readonly editable: boolean;
  readonly removable: boolean;
  readonly unavailableReason: string | null;
  readonly installTargets: readonly {
    readonly harness: Harness;
    readonly available: boolean;
    readonly reason: string | null;
    readonly destination: string;
    /** Source fields with no equivalent here; names only, never values. */
    readonly droppedFields?: readonly string[];
    /** Field mappings and cautions applied by the conversion. */
    readonly conversions?: readonly string[];
  }[];
  /** Scope, sharing, link and bundle disclosures kept out of the row description. */
  readonly notes?: readonly string[];
}

/** One skill copy a transfer would write, or wrote. */
interface SkillCopyAction {
  readonly name: string;
  readonly operation: "add" | "replace";
  readonly to: readonly Harness[];
  readonly destination: string;
  readonly droppedFields: readonly string[];
  readonly status: "planned" | "applied" | "failed";
  readonly message: string | null;
}

export interface SkillCopyPlan {
  readonly actions: readonly SkillCopyAction[];
  readonly conflicts: readonly {
    readonly name: string;
    readonly reason: string;
  }[];
  readonly skipped: readonly {
    readonly name: string;
    readonly harness: Harness;
    readonly reason: string;
  }[];
  readonly inSync: number;
}

export interface PluginVerification {
  readonly itemId: string;
  readonly protocolMajor: number;
  readonly protocolState: "compatible" | "rejected" | "unknown";
  readonly capabilities: readonly string[];
  readonly transcriptApproved: boolean;
  readonly networkApproved: boolean;
  readonly limits: readonly {
    readonly label: string;
    readonly value: string;
  }[];
  readonly evidence: readonly string[];
  readonly sandboxDisclosure: string;
}

export interface ProxyStatus {
  readonly meta: RouteMeta;
  readonly proxyEnabled: boolean;
  readonly proxyStatus: "inactive" | "active" | "unavailable";
  readonly detail: string;
  readonly contextBreakdownAvailable: boolean;
}

export interface ProxyPreview {
  readonly consentToken: string;
  readonly bindAddress: string;
  readonly inspectedContent: readonly string[];
  readonly neverPersisted: readonly string[];
  readonly fallbackBehavior: string;
  readonly redactionBehavior: string;
}

interface HealthDimension {
  readonly id: string;
  readonly name: string;
  readonly state: HealthState;
  readonly detail: string;
  readonly actionLabel: string | null;
  readonly lastSuccessAt: string | null;
  readonly lastFailureAt: string | null;
  readonly failureCategory: string | null;
}

export interface HealthResponse {
  readonly meta: RouteMeta;
  readonly dimensions: readonly HealthDimension[];
  readonly currentQuarantineCount: number;
  readonly lifetimeQuarantineCount: number;
  readonly firstAffectedObservationId: string | null;
  readonly drainPendingCount: number;
  readonly drainPendingBytes: number;
  readonly drainLagSeconds: number | null;
  readonly spoolCapReason: string | null;
  readonly writerOwner: string | null;
  readonly schemaVersion: number;
  readonly deriveVersion: number;
  readonly lastIntegrityResult: string | null;
}

export interface DoctorReport {
  readonly overall: HealthState;
  readonly checks: readonly {
    readonly name: string;
    readonly state: HealthState;
    readonly detail: string;
  }[];
}

export interface BundlePreview {
  readonly files: readonly string[];
  readonly exclusions: readonly string[];
  readonly redactions: readonly string[];
  readonly estimatedBytes: number;
}

export interface BackupInfo {
  readonly path: string;
  readonly createdAt: string;
  readonly byteLength: number;
  readonly sessionCount: number;
  readonly scope: string;
}

export interface BackupRestorePreview {
  readonly previewToken: string;
  readonly backup: BackupInfo;
  readonly currentSessionCount: number;
}

export interface BackupRestoreReceipt {
  readonly recoveryPath: string;
  readonly restoredSessionCount: number;
  readonly integrityResult: string;
}

export interface McpCheck {
  readonly itemId: string;
  readonly name: string;
  readonly harnesses: readonly Harness[];
  readonly status: "up" | "login_required" | "down" | "unknown";
  /** Cause when the server is not up. */
  readonly detail: string | null;
  readonly tools: number | null;
}

export interface DesktopSettings {
  readonly proxy_enabled: boolean;
  readonly search_mcp_enabled: boolean;
  readonly retention_days: number | null;
  /** File given to Claude Code with --mcp-config. */
  readonly claude_mcp_config: string | null;
  readonly updater_choice: "automatic" | "notify" | "manual";
  readonly crash_reports_enabled: boolean;
  readonly appearance: "system" | "light" | "dark";
}

export interface DesktopCapabilities {
  readonly updates: {
    readonly available: boolean;
    readonly reason: string | null;
  };
}

export interface UpdateStatus {
  readonly state: "current" | "available" | "unavailable" | "checking";
  readonly currentVersion: string;
  readonly availableVersion: string | null;
  readonly checkedAt: string | null;
  readonly detail: string;
}

export type RoutePath =
  | "/onboarding"
  | "/dashboard"
  | "/sessions"
  | "/metrics"
  | "/inventory"
  | "/health"
  | "/data"
  | "/settings";

/** Applies the public omission-preserving patch semantics used by desktop forms. */
export function applySettingsPatch<T extends Readonly<Record<string, unknown>>>(
  current: T,
  patch: SettingsPatch,
): T & SettingsPatch {
  return { ...current, ...patch };
}

export type EncryptionStatus =
  | { readonly state: "off" }
  | { readonly state: "locked" }
  | { readonly state: "unlocked"; readonly expires_at: number };

export interface EncryptionReceipt {
  /** Replaces a forgotten passkey. Shown once. */
  readonly recoveryKey: string;
  readonly plainBackupsElsewhere: number;
  readonly backupProblem: string | null;
}

export interface CommandClient {
  /** The encryption commands up to `lockHistory` work before history is open. */
  getEncryptionStatus(): Promise<EncryptionStatus>;
  unlockHistory(passkey: string): Promise<EncryptionStatus>;
  recoverHistory(
    recoveryKey: string,
    newPasskey: string,
  ): Promise<EncryptionStatus>;
  lockHistory(): Promise<EncryptionStatus>;
  turnOnEncryption(passkey: string): Promise<EncryptionReceipt>;
  turnOffEncryption(): Promise<void>;
  /** Resolves once local history is open. Every command below needs it. */
  waitForHistory(): Promise<void>;
  getCapabilities(): Promise<DesktopCapabilities>;
  getBootstrap(): Promise<BootstrapResponse>;
  getOnboarding(): Promise<OnboardingResponse>;
  previewCaptureSetup(
    harness: Harness,
    operation: CaptureSetupOperation,
  ): Promise<CaptureSetupPreview>;
  applyCaptureSetup(previewToken: string): Promise<CaptureSetupReceipt>;
  completeOnboarding(
    request: CompleteOnboardingRequest,
  ): Promise<ActionReceipt>;
  getDashboard(): Promise<DashboardResponse>;
  searchSessions(filters: SessionFilters): Promise<SessionSearchResponse>;
  getSession(sessionId: string): Promise<SessionRecord>;
  getToolCallStats(filters: ToolCallFilters): Promise<ToolCallStatsResponse>;
  getToolCallSamples(
    request: ToolCallSampleRequest,
  ): Promise<ToolCallSamplesResponse>;
  getSetupMetrics(filters: ToolCallFilters): Promise<SetupMetricsResponse>;
  /** The session as Markdown, with its secrets filtered out. */
  getSessionMarkdown(sessionId: string): Promise<string>;
  previewResume(sessionId: string): Promise<ResumePreview>;
  resumeSession(sessionId: string): Promise<ActionReceipt>;
  previewSessionDeletion(sessionId: string): Promise<SessionDeletionPreview>;
  deleteSession(
    sessionId: string,
    previewToken: string,
    /** Also deletes the copy kept by the agent that recorded it. */
    everywhere: boolean,
  ): Promise<DeletionReceipt>;
  previewRetention(days: number): Promise<RetentionPreview>;
  applyRetention(previewToken: string): Promise<DeletionReceipt>;
  deleteAll(confirmation: string): Promise<DeletionReceipt>;
  createBackup(destination?: string): Promise<BackupInfo>;
  listBackups(): Promise<readonly BackupInfo[]>;
  previewBackupRestore(path: string): Promise<BackupRestorePreview>;
  restoreBackup(previewToken: string): Promise<BackupRestoreReceipt>;
  getInventory(): Promise<InventoryResponse>;
  /** Connects to one MCP server, or to every enabled one of the person's own. */
  checkMcpServers(itemId: string | null): Promise<readonly McpCheck[]>;
  getInventoryDocument(itemId: string): Promise<InventoryDocument>;
  saveInventoryDocument(
    itemId: string,
    revision: string,
    content: string,
  ): Promise<ActionReceipt>;
  removeInventoryItem(itemId: string, revision: string): Promise<ActionReceipt>;
  installInventoryItem(
    itemId: string,
    revision: string,
    harness: Harness,
  ): Promise<ActionReceipt>;
  /** Copies one harness's user-level skills into others; a preview unless `apply`. */
  copySkills(
    from: Harness,
    to: readonly Harness[],
    apply: boolean,
  ): Promise<SkillCopyPlan>;
  /** Turns an MCP server on or off; its configuration is kept either way. */
  setInventoryItemEnabled(
    itemId: string,
    revision: string,
    enabled: boolean,
  ): Promise<ActionReceipt>;
  getPluginVerification(itemId: string): Promise<PluginVerification>;
  /** Calls `listener` whenever a background import stores new history; returns an unsubscribe. */
  onHistoryImported(listener: () => void): () => void;
  /** Calls `listener` when the menu bar asks for Settings; returns an unsubscribe. */
  onOpenSettings(listener: () => void): () => void;
  /**
   * Keeps the window open when the user closes it and calls `ask` with the
   * function that closes it. Returns the release.
   */
  onWindowClose(ask: (close: () => void) => void): () => void;
  getProxyStatus(): Promise<ProxyStatus>;
  previewProxy(): Promise<ProxyPreview>;
  setProxyEnabled(
    enabled: boolean,
    consentToken: string | null,
  ): Promise<ProxyStatus>;
  getHealth(): Promise<HealthResponse>;
  retryHealth(dimensionId: string): Promise<HealthResponse>;
  runDoctor(): Promise<DoctorReport>;
  previewBundle(): Promise<BundlePreview>;
  createBundle(): Promise<ActionReceipt>;
  getSettings(): Promise<DesktopSettings>;
  patchSettings(patch: SettingsPatch): Promise<DesktopSettings>;
  patchDesktopPreferences(
    patch: Readonly<
      Partial<
        Pick<
          DesktopSettings,
          "updater_choice" | "crash_reports_enabled" | "appearance"
        >
      >
    >,
  ): Promise<DesktopSettings>;
  /** Asks GitHub for the latest release. Call it only when the person asks. */
  checkForUpdates(): Promise<UpdateStatus>;
  /** Opens the latest release in the browser. */
  openReleasePage(): Promise<void>;
}
