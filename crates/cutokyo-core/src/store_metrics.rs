//! Setup metrics: the numbers that show where a personal agent setup wastes effort.
//!
//! Every query starts from `sessions` and seeks each fact table through its
//! `(session_id, time)` index, because the fact tables have no time-only index.
//! Facts a harness does not record stay unknown instead of becoming zero. Readers walk
//! sessions in start order so [`Forks`] can drop what a forked session copied.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use cutokyo_domain::{CLAUDE_COMPACTION_PREFIX, CLAUDE_INTERRUPT_PREFIX, is_machine_message};

use crate::redaction::{RedactionBoundary, Redactor};

use super::{
    ContractError, ErrorCode, Harness, ReadStore, Result, Timestamp, open_read_connection,
    reads::{FileReads, read_file_reads},
    sqlite_error,
    waits::{SlowProgram, TurnTime, Waits, read_waits},
};

/// Most repeat-failure programs returned.
const MAX_REPEAT_FAILURES: usize = 10;
/// Fewest failures before a program counts as a repeat failure.
const REPEAT_FAILURE_THRESHOLD: u64 = 3;
/// Most projects returned.
const MAX_PROJECTS: usize = 10;
/// Characters of a user message read to classify it.
const MESSAGE_PREFIX_CHARS: u32 = 120;
/// Characters of a shell command read to name its program.
const COMMAND_PREFIX_CHARS: u32 = 1_000;
/// Finished calls at the start of each session that count as its warm-up.
const WARMUP_CALLS: usize = 10;
/// Shortest stretch of agent work whose reply counts as waiting for the person; a
/// quicker one is a conversation, where nothing was left idle.
const WAITED_AFTER_SECONDS: i64 = 60;
/// Longest wait counted as time lost. After an hour the person was likely away.
const PERSON_WAIT_LIMIT_SECONDS: u64 = 3_600;
/// Request sizes above which providers charge another list price, so requests are
/// grouped by them and never priced as one large request.
const PRICE_TIERS: [u64; 3] = [100_000, 200_000, 272_000];
/// Most sessions returned by token use.
const MAX_HEAVIEST_SESSIONS: usize = 5;
/// Characters of a failure's output kept as its kind's example.
const FAILURE_EXAMPLE_CHARS: usize = 160;
/// Characters of a failure's output read and redacted before the example is cut, so a
/// secret that crosses the cut is still seen whole.
const FAILURE_OUTPUT_CHARS: u32 = 4_000;
/// Failure kinds and the output phrases that name them, checked in order so the
/// most specific cause wins (a timed-out Python run is a timeout, not a traceback).
const FAILURE_KINDS: [(&str, &[&str]); 11] = [
    (
        "invalid_arguments",
        &[
            "Input validation error",
            "InputValidationError",
            "invalid_request",
        ],
    ),
    (
        "disk_full",
        &["EDQUOT", "Disk quota", "No space left on device"],
    ),
    (
        "killed",
        &["Exit code 137", "Exit code 143", "Exit code 144"],
    ),
    ("timeout", &["timed out", "Timed out"]),
    (
        "missing_module",
        &[
            "ModuleNotFoundError",
            "No module named",
            "Cannot find module",
        ],
    ),
    ("missing_command", &["command not found", "Exit code 127"]),
    (
        "missing_file",
        &[
            "No such file or directory",
            "File does not exist",
            "cannot access",
            "ENOENT",
        ],
    ),
    (
        "stale_edit",
        &[
            "String to replace not found",
            "modified since read",
            "has not been read yet",
        ],
    ),
    ("permission", &["Permission denied", "EACCES"]),
    (
        "network",
        &[
            "Connection refused",
            "Could not resolve host",
            "Connection reset",
        ],
    ),
    ("traceback", &["Traceback (most recent call last)"]),
];
/// Kind of a failure no phrase matched.
const OTHER_FAILURE: &str = "other";

/// Native names of shell-execution tools: Claude Code, Codex, `OpenCode`, Antigravity.
pub(super) const SHELL_TOOLS: [&str; 5] = ["Bash", "PowerShell", "shell", "bash", "run_command"];
/// Input fields that hold a shell command, across harnesses.
pub(super) const COMMAND_FIELDS: [&str; 2] = ["command", "CommandLine"];
/// Failed-call outputs written when a rule, hook, the person or worktree isolation
/// refused the call, so the agent made no mistake.
const BLOCKED_PREFIXES: [&str; 9] = [
    "The user doesn't want to proceed with this tool use",
    "Permission for this tool use was denied",
    "Permission for this command was denied",
    "Skill execution blocked by permission rules",
    "This session is isolated in the worktree",
    "PreToolUse:",
    "<tool_use_error>Blocked:",
    "The user rejected permission to use this specific tool call",
    "The user has specified a rule which prevents you from using this specific tool call",
];
/// Phrases that suggest a shell command failed even though it exited zero. Generic
/// `error:` is left out because source code and logs print it on success. A hand
/// audit found these phrases also appear in probes and printed logs, so the count is
/// reported beside agent failures and never added to them.
const OUTPUT_ERROR_PHRASES: [&str; 7] = [
    "command not found",
    "No such file or directory",
    "Traceback (most recent call last)",
    "fatal:",
    "Permission denied",
    "cannot access",
    "Unknown option",
];
/// Claude Code native IDs are global, so a forked session's copied history repeats
/// them. Other harnesses key facts by file offset or digest, which repeat by chance.
pub(super) const FORKING_HARNESS: &str = "claude_code";
/// A tool call's output as stored: a JSON string, so its text starts at the second
/// character. Matching the encoded text skips a JSON parse per check, and is exact
/// because no blocked prefix or error phrase holds a character JSON escapes.
const OUTPUT_SQL: &str = "coalesce(t.output_json, '')";
/// A tool call's output as text: the decoded string, or the raw JSON otherwise.
const OUTPUT_TEXT_SQL: &str =
    "CASE WHEN json_valid(t.output_json) AND json_type(t.output_json) = 'text'
    THEN json_extract(t.output_json, '$') ELSE coalesce(t.output_json, '') END";
/// The command a shell tool call ran.
pub(super) const COMMAND_SQL: &str = "CASE json_type(t.input_json, '$.command')
    WHEN 'array' THEN json_extract(t.input_json, '$.command[#-1]')
    ELSE coalesce(json_extract(t.input_json, '$.command'),
                  json_extract(t.input_json, '$.CommandLine')) END";
/// Openings of a person correcting the agent, lowercased, in English and Portuguese.
const CORRECTION_PREFIXES: [&str; 16] = [
    "no,",
    "no.",
    "nope",
    "wrong",
    "actually",
    "i said",
    "stop",
    "that's not",
    "thats not",
    "why did you",
    "you didn't",
    "não",
    "nao,",
    "nao ",
    "errado",
    "eu disse",
];

/// Words that follow an English "no" that corrects. In Portuguese "no" means "in the",
/// so "no painel, mude a cor" is a request, and "no" alone says nothing.
const WORDS_AFTER_NO: [&str; 27] = [
    "a", "but", "do", "don't", "dont", "i", "i'm", "it", "it's", "its", "just", "keep", "mate",
    "need", "no", "not", "please", "stop", "that", "that's", "the", "there", "this", "use", "wait",
    "we", "you",
];

/// Time and harness bounds for one metrics read.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MetricsWindow {
    /// Inclusive start; `None` reads from the beginning.
    pub from: Option<Timestamp>,
    /// Exclusive end; `None` reads to the newest fact.
    pub to: Option<Timestamp>,
    /// Exact harness.
    pub harness: Option<Harness>,
    /// MCP servers installed in `OpenCode`. It joins server and tool as
    /// `server_tool`, so only a known name tells where the server ends.
    pub opencode_servers: Vec<String>,
}

/// Metrics for one harness in a window.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HarnessMetrics {
    /// Harness.
    pub harness: Harness,
    /// Sessions started in the window.
    pub sessions: u64,
    /// Tool calls that finished, successfully or not.
    pub finished_tool_calls: u64,
    /// Tool calls that failed.
    pub failed_tool_calls: u64,
    /// Failed calls that a rule, hook, the person or worktree isolation refused.
    pub blocked_tool_calls: u64,
    /// Shell calls that succeeded but printed an error phrase; not agent failures.
    pub output_error_calls: u64,
    /// Agent failures early in sessions and on first use of a program.
    pub warmup: WarmupCurve,
    /// Sessions with at most one user message and no tool calls, usually headless
    /// one-shot runs; they dilute every per-session average.
    pub one_shot_sessions: u64,
    /// Messages the person wrote.
    pub human_messages: u64,
    /// Interrupted turns, when the harness records them.
    pub interrupts: Option<u64>,
    /// Human messages that open like a correction.
    pub corrections: u64,
    /// Context compactions, when the harness records them.
    pub compactions: Option<u64>,
    /// Total input of the requests that reported cache reads.
    pub cache_input_tokens: Option<u64>,
    /// Cache reads within that input.
    pub cache_read_tokens: Option<u64>,
    /// Median seconds from a human message to the agent's last reply or tool call before the next one.
    pub median_autonomy_seconds: Option<u64>,
    /// What finished turns spent their time on, when the harness records turn ends.
    pub turn_time: Option<TurnTime>,
    /// How long agents waited for the person's next message.
    pub person_wait: PersonWait,
    /// File reads through the harness's own read tool; null when it has none.
    pub file_reads: Option<FileReads>,
}

/// Waits from an agent's last activity to the person's next message in that session,
/// after the agent worked for at least a minute.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PersonWait {
    /// Waits of at most an hour.
    pub waits: u64,
    /// Their median length in seconds.
    pub median_seconds: Option<u64>,
    /// Their total length in seconds; agents waiting side by side each count.
    pub seconds: u64,
    /// Waits over an hour, when the person was likely away. Not in the other fields.
    pub long_waits: u64,
}

impl PersonWait {
    fn from_waits(waits: Vec<u64>) -> Self {
        let (mut short, long) = waits
            .into_iter()
            .partition::<Vec<_>, _>(|wait| *wait <= PERSON_WAIT_LIMIT_SECONDS);
        Self {
            waits: short.len() as u64,
            seconds: short.iter().sum(),
            median_seconds: median(&mut short),
            long_waits: long.len() as u64,
        }
    }
}

/// Agent failures (failed calls that were not blocked) split by
/// how far into a session, and how new to it, each call was.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WarmupCurve {
    /// Finished calls among the first ten of each session.
    pub warmup_calls: u64,
    /// Agent failures among them.
    pub warmup_failures: u64,
    /// Finished calls after the first ten.
    pub settled_calls: u64,
    /// Agent failures among them.
    pub settled_failures: u64,
    /// Shell calls running a program for the first time in their session.
    pub first_use_calls: u64,
    /// Agent failures among them.
    pub first_use_failures: u64,
    /// Shell calls running a program the session already ran.
    pub later_use_calls: u64,
    /// Agent failures among them.
    pub later_use_failures: u64,
}

/// One program whose shell commands keep failing.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepeatFailure {
    /// Program name, without its directory.
    pub program: String,
    /// Native shell tool name that ran it most often.
    pub tool_name: String,
    /// Failed calls.
    pub failures: u64,
}

/// Call outcomes for one MCP server.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpServerMetrics {
    /// Server name as it appears in native tool names.
    pub server: String,
    /// All calls.
    pub calls: u64,
    /// Failed calls.
    pub failed: u64,
    /// When the newest successful call started; null when none succeeded.
    pub last_succeeded_at: Option<String>,
    /// Failed calls after that one, refusals excluded: above zero, the server may be down.
    pub failures_since: u64,
}

/// Calls of one MCP server, gathered in session order.
#[derive(Default)]
struct ServerTally {
    calls: u64,
    failed: u64,
    last_success: Option<(i64, String)>,
    failed_at: Vec<i64>,
}

impl ServerTally {
    fn record(&mut self, state: &str, blocked: bool, at: (i64, String)) {
        self.calls += 1;
        self.failed += u64::from(state == "failed");
        if state == "succeeded" {
            self.last_success = self.last_success.take().max(Some(at));
        } else if state == "failed" && !blocked {
            self.failed_at.push(at.0);
        }
    }
}

/// Token use for one project.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectUsage {
    /// Project name or path; `None` for sessions without a project.
    pub project: Option<String>,
    /// Folder of the project, when known; it tells apart projects that share a name.
    #[serde(default)]
    pub project_path: Option<String>,
    /// Sessions with usage in the window.
    pub sessions: u64,
    /// Total input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Provider-reported cost, when any request reported one.
    pub provider_cost_micros: Option<u64>,
    /// Token use by model and request size, to price at public list prices. Left out
    /// when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelTokens>,
    /// Length of finished turns in seconds; null when no turn end is recorded.
    pub busy_seconds: Option<u64>,
    /// Seconds agents waited for the person, as in [`PersonWait::seconds`].
    pub person_wait_seconds: u64,
    /// Agent failures early in sessions and on first use of a program.
    pub warmup: WarmupCurve,
}

/// Tokens one model used in requests of similar size.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelTokens {
    /// Model name as the harness reported it; null when unreported.
    pub model: Option<String>,
    /// Requests summed here, all in the same list-price tier.
    pub requests: u64,
    /// Total input tokens, cache reads and writes included.
    pub input_tokens: u64,
    /// Cache reads within that input.
    pub cache_read_tokens: u64,
    /// Cache writes within that input.
    pub cache_write_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Provider-reported cost, when any request reported one.
    pub provider_cost_micros: Option<u64>,
}

/// Agent failures sharing one cause.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FailureKind {
    /// Cause: `invalid_arguments`, `disk_full`, `killed`, `timeout`, `missing_module`, `missing_command`,
    /// `missing_file`, `stale_edit`, `permission`, `network`, `traceback` or `other`.
    pub kind: String,
    /// Agent failures (refusals excluded).
    pub failures: u64,
    /// Native tool name of the first such failure.
    pub tool_name: String,
    /// Start of that failure's output with secrets redacted; null when the redactor
    /// is unavailable.
    pub example: Option<String>,
}

/// Token use of one session.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionUsage {
    /// Cutokyo session identifier.
    pub session_id: String,
    /// Harness.
    pub harness: Harness,
    /// Session title, when known.
    pub title: Option<String>,
    /// Project name or path, when known.
    pub project: Option<String>,
    /// Total input tokens, cache reads included.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Tool calls that finished in the window; input per call shows how much context
    /// each step re-read.
    pub finished_tool_calls: u64,
}

/// Every stored setup metric for one window.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupMetrics {
    /// Per-harness metrics, by harness name.
    pub harnesses: Vec<HarnessMetrics>,
    /// Programs failing at least three times, most failures first.
    pub repeat_failures: Vec<RepeatFailure>,
    /// Shell programs agents waited for, most total time first.
    pub slow_programs: Vec<SlowProgram>,
    /// Agent failures by cause, most failures first.
    pub failure_kinds: Vec<FailureKind>,
    /// Sessions with the most tokens, largest first.
    pub heaviest_sessions: Vec<SessionUsage>,
    /// MCP servers with calls, most calls first.
    pub mcp_servers: Vec<McpServerMetrics>,
    /// Projects by total tokens, largest first.
    pub projects: Vec<ProjectUsage>,
    /// Skill names invoked, with call counts.
    pub skills_used: BTreeMap<String, u64>,
}

pub(super) struct Bounds {
    from: i64,
    to: i64,
    harness: Option<String>,
}

impl Bounds {
    pub(super) fn new(window: &MetricsWindow) -> Self {
        Self {
            from: window
                .from
                .as_ref()
                .map_or(i64::MIN, Timestamp::unix_timestamp),
            to: window
                .to
                .as_ref()
                .map_or(i64::MAX, Timestamp::unix_timestamp),
            harness: window.harness.map(|harness| harness.as_str().to_owned()),
        }
    }

    pub(super) fn params(&self) -> [&dyn rusqlite::ToSql; 3] {
        [&self.from, &self.to, &self.harness]
    }
}

#[derive(Default)]
struct HarnessAccumulator {
    sessions: u64,
    one_shot_sessions: u64,
    finished_tool_calls: u64,
    failed_tool_calls: u64,
    blocked_tool_calls: u64,
    output_error_calls: u64,
    warmup: WarmupCurve,
    human_messages: u64,
    interrupts: u64,
    corrections: u64,
    compactions: u64,
    cache: Option<(u64, u64)>,
    spans: Vec<u64>,
    person_waits: Vec<u64>,
}

pub(super) fn decode_harness(value: &str) -> Result<Harness> {
    serde_json::from_value(serde_json::Value::String(value.to_owned())).map_err(|_| {
        ContractError::new(
            ErrorCode::InvalidContract,
            "stored harness is not supported",
        )
    })
}

pub(super) fn count(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

/// Whether the harness writes interrupt and compaction markers into user messages.
fn records_turn_markers(harness: Harness) -> bool {
    harness == Harness::ClaudeCode
}

fn is_correction(text: &str) -> bool {
    let opening = text.trim_start().to_lowercase();
    CORRECTION_PREFIXES
        .iter()
        .any(|prefix| opening.starts_with(prefix))
        || opening.strip_prefix("no ").is_some_and(|rest| {
            let word = rest
                .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
                .find(|word| !word.is_empty())
                .unwrap_or_default();
            WORDS_AFTER_NO.contains(&word.replace('’', "'").as_str())
        })
}

/// Steps skipped when another step follows them.
const SETUP_STEPS: [&str; 8] = [
    "cd",
    "sleep",
    "export",
    "set",
    "pushd",
    "source",
    "Set-Location",
    "Start-Sleep",
];
/// Programs that finish at once, so a command that also runs another program spends
/// its time on that one.
const QUICK_PROGRAMS: [&str; 33] = [
    ".", "[", "awk", "basename", "cat", "chmod", "cp", "cut", "date", "dirname", "echo", "grep",
    "head", "ln", "ls", "mkdir", "mv", "printf", "pwd", "read", "rg", "rm", "sed", "sort", "tail",
    "tee", "test", "touch", "tr", "true", "uniq", "wc", "which",
];
/// Programs that run the next word as the real program.
const WRAPPERS: [&str; 8] = [
    "timeout", "env", "nice", "nohup", "time", "sudo", "stdbuf", "exec",
];
/// Shell keywords whose real program follows `do` or `then`.
const COMPOUND_KEYWORDS: [&str; 4] = ["for", "while", "until", "if"];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Skipping {
    Nothing,
    SetupStep,
    WrapperArguments,
    CompoundHeader,
}

fn is_assignment(token: &str) -> bool {
    token.split_once('=').is_some_and(|(name, _)| {
        // PowerShell writes `$env:NAME='x'`.
        let name = name.strip_prefix("$env:").unwrap_or(name);
        let name = name.strip_prefix('$').unwrap_or(name);
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn is_duration(token: &str) -> bool {
    let digits = token.trim_end_matches(['s', 'm', 'h', 'd']);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Names the program a shell command runs. Setup steps (`cd`, `sleep`, `export`),
/// variable assignments, wrappers (`timeout`, `env`) and loop headers are skipped.
#[must_use]
pub fn command_program(command: &str) -> Option<String> {
    first_program(command, &[])
}

/// Names the program a shell command spends its time on: the first that is not quick,
/// or the first of all. Expects a command without heredoc bodies.
pub(super) fn timed_program(command: &str) -> Option<String> {
    first_program(command, &QUICK_PROGRAMS).or_else(|| command_program(command))
}

/// The first program of a command that is neither a setup step nor in `skipped`.
fn first_program(command: &str, skipped: &[&str]) -> Option<String> {
    let steps = command.replace('\n', " ; ");
    let tokens = shlex::split(&steps)
        .unwrap_or_else(|| steps.split_whitespace().map(str::to_owned).collect());
    let mut skipping = Skipping::Nothing;
    for (index, raw) in tokens.iter().enumerate() {
        let ends_step = raw.ends_with(';');
        let token = raw.trim_end_matches(';');
        let separator = token.is_empty() || matches!(token, "&&" | "||" | ";" | "|" | "&");
        match skipping {
            Skipping::SetupStep => {
                if ends_step || separator {
                    skipping = Skipping::Nothing;
                }
                continue;
            }
            Skipping::CompoundHeader => {
                if matches!(token, "do" | "then") {
                    skipping = Skipping::Nothing;
                }
                continue;
            }
            Skipping::WrapperArguments
                if token.starts_with('-') || is_duration(token) || is_assignment(token) =>
            {
                continue;
            }
            Skipping::WrapperArguments | Skipping::Nothing => skipping = Skipping::Nothing,
        }
        if separator || is_assignment(token) {
            continue;
        }
        // PowerShell also spaces the sign: `$name = value;`.
        if token.starts_with('$') && tokens.get(index + 1).is_some_and(|next| next == "=") {
            skipping = Skipping::SetupStep;
            continue;
        }
        let program = token.rsplit(['/', '\\']).next().unwrap_or(token);
        if SETUP_STEPS.contains(&program) || skipped.contains(&program) {
            if !ends_step {
                skipping = Skipping::SetupStep;
            }
        } else if WRAPPERS.contains(&program) {
            if !ends_step {
                skipping = Skipping::WrapperArguments;
            }
        } else if COMPOUND_KEYWORDS.contains(&program) {
            skipping = Skipping::CompoundHeader;
        } else if !program.is_empty() {
            return Some(program.to_owned());
        }
    }
    None
}

/// Names the MCP server in a Claude (`mcp__server__tool`) or Codex (`mcp:server:tool`) tool name.
#[must_use]
pub fn mcp_server(tool_name: &str) -> Option<&str> {
    let server = if let Some(rest) = tool_name.strip_prefix("mcp__") {
        rest.split_once("__")?.0
    } else {
        tool_name.strip_prefix("mcp:")?.split_once(':')?.0
    };
    (!server.is_empty()).then_some(server)
}

/// Names the installed MCP server in an `OpenCode` (`server_tool`) tool name,
/// where `OpenCode` writes other characters than letters, digits, `_` and `-` as `_`.
#[must_use]
fn opencode_server<'a>(tool_name: &str, installed: &'a [String]) -> Option<&'a str> {
    installed
        .iter()
        .filter(|server| {
            tool_name
                .strip_prefix(&native_name(server))
                .is_some_and(|rest| rest.starts_with('_'))
        })
        .max_by_key(|server| server.len())
        .map(String::as_str)
}

/// Skills whose `SKILL.md` a tool input names. Codex, `OpenCode` and Antigravity
/// load a skill by reading that file.
#[must_use]
fn skills_read(input: &str) -> BTreeSet<String> {
    let mut parts = input.split("SKILL.md").collect::<Vec<_>>();
    parts.pop();
    parts
        .into_iter()
        .filter_map(|before| {
            let folder = before.trim_end_matches(['/', '\\']);
            let name = folder
                .rsplit(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .next()?;
            (folder.len() < before.len() && !name.is_empty()).then(|| name.to_owned())
        })
        .collect()
}

/// A skill or server name as agents write it inside tool names.
fn native_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn median(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let middle = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        values[middle - 1].midpoint(values[middle])
    } else {
        values[middle]
    })
}

/// Keeps one copy of each fact a forked session repeated under the same native ID: the
/// copy in the first session seen. Readers that walk sessions in start order keep the
/// original.
#[derive(Default)]
pub(super) struct Forks(HashMap<String, String>);

impl Forks {
    /// Whether this row is the kept copy.
    pub(super) fn keeps(&mut self, harness: &str, session: &str, native: Option<String>) -> bool {
        let Some(native) = native.filter(|_| harness == FORKING_HARNESS) else {
            return true;
        };
        self.0.entry(native).or_insert_with(|| session.to_owned()) == session
    }
}

/// The rows of `requests` that [`Forks`] would keep: a copied request stays only in the
/// first session that has it. Written in SQL because its reader adds the rows up there.
pub(super) fn without_fork_copies_sql(requests: &str) -> String {
    format!(
        "SELECT * FROM (
             SELECT r.*, s.harness, first_value(r.session_id) OVER (
                 PARTITION BY s.harness, r.native_usage_key
                 ORDER BY s.started_at_epoch, r.session_id
             ) AS original
             FROM ({requests}) r JOIN sessions s USING (session_id))
         WHERE harness <> '{FORKING_HARNESS}' OR session_id = original"
    )
}

pub(super) fn shell_tools_sql() -> String {
    SHELL_TOOLS.map(|tool| format!("'{tool}'")).join(", ")
}

/// Whether a failed call was refused rather than attempted.
pub(super) fn blocked_sql() -> String {
    let prefixes = BLOCKED_PREFIXES
        .map(|prefix| {
            format!(
                "substr({OUTPUT_SQL}, 2, {}) = '{}'",
                prefix.chars().count(),
                prefix.replace('\'', "''")
            )
        })
        .join(" OR ");
    format!("(t.state = 'failed' AND ({prefixes}))")
}

/// Whether a successful shell call printed a clear error.
fn output_error_sql() -> String {
    let phrases = OUTPUT_ERROR_PHRASES
        .map(|phrase| format!("instr({OUTPUT_SQL}, '{phrase}') > 0"))
        .join(" OR ");
    format!(
        "(t.state = 'succeeded' AND t.tool_name IN ({}) AND ({phrases}))",
        shell_tools_sql()
    )
}

/// The kind of a failed call, from the first [`FAILURE_KINDS`] phrase its output holds.
fn failure_kind_sql() -> String {
    let arms = FAILURE_KINDS
        .iter()
        .map(|(kind, phrases)| {
            let test = phrases
                .iter()
                .map(|phrase| format!("instr({OUTPUT_SQL}, '{phrase}') > 0"))
                .collect::<Vec<_>>()
                .join(" OR ");
            format!("WHEN {test} THEN '{kind}'")
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!("CASE {arms} ELSE '{OTHER_FAILURE}' END")
}

impl WarmupCurve {
    fn record(&mut self, early: bool, first_use: Option<bool>, failure: bool) {
        let failure = u64::from(failure);
        if early {
            self.warmup_calls += 1;
            self.warmup_failures += failure;
        } else {
            self.settled_calls += 1;
            self.settled_failures += failure;
        }
        match first_use {
            Some(true) => {
                self.first_use_calls += 1;
                self.first_use_failures += failure;
            }
            Some(false) => {
                self.later_use_calls += 1;
                self.later_use_failures += failure;
            }
            None => {}
        }
    }
}

impl ReadStore {
    /// Reads every stored setup metric for one window.
    ///
    /// # Errors
    ///
    /// Returns invalid input for an inverted window, or a store read error.
    pub fn setup_metrics(&self, window: &MetricsWindow) -> Result<SetupMetrics> {
        if let (Some(from), Some(to)) = (&window.from, &window.to)
            && from.unix_timestamp() >= to.unix_timestamp()
        {
            return Err(ContractError::new(
                ErrorCode::InvalidInput,
                "metrics window must start before it ends",
            ));
        }
        let mut connection = open_read_connection(&self.path)?;
        let transaction = connection
            .transaction()
            .map_err(|error| sqlite_error("begin metrics snapshot", &error))?;
        let bounds = Bounds::new(window);
        let mut harnesses = BTreeMap::<String, HarnessAccumulator>::new();
        read_sessions(&transaction, &bounds, &mut harnesses)?;
        let calls = read_calls(
            &transaction,
            &bounds,
            &window.opencode_servers,
            &mut harnesses,
        )?;
        let project_waits = read_messages(&transaction, &bounds, &mut harnesses)?;
        let UsageRanking {
            mut projects,
            sessions: mut heaviest_sessions,
        } = read_usage(&transaction, &bounds, &mut harnesses)?;
        for session in &mut heaviest_sessions {
            session.finished_tool_calls = calls
                .session_calls
                .get(&session.session_id)
                .copied()
                .unwrap_or(0);
        }
        let Waits {
            mut turn_time,
            mut project_seconds,
            slow_programs,
        } = read_waits(&transaction, &bounds)?;
        for (id, project) in &mut projects {
            if let Some(curve) = calls.projects.get(id) {
                project.warmup = curve.clone();
            }
            project.busy_seconds = project_seconds.remove(id);
            project.person_wait_seconds = project_waits.get(id).copied().unwrap_or(0);
        }
        let projects = projects.into_iter().map(|(_, project)| project).collect();
        let mut file_reads = read_file_reads(&transaction, &bounds)?;
        let metrics = SetupMetrics {
            repeat_failures: repeat_failures(calls.failing_programs),
            slow_programs,
            failure_kinds: failure_kinds(calls.failure_kinds),
            heaviest_sessions,
            mcp_servers: mcp_servers(calls.servers),
            projects,
            skills_used: calls.skills,
            harnesses: harnesses
                .into_iter()
                .map(|(name, mut acc)| {
                    let harness = decode_harness(&name)?;
                    let markers = records_turn_markers(harness);
                    Ok(HarnessMetrics {
                        harness,
                        sessions: acc.sessions,
                        one_shot_sessions: acc.one_shot_sessions,
                        finished_tool_calls: acc.finished_tool_calls,
                        failed_tool_calls: acc.failed_tool_calls,
                        blocked_tool_calls: acc.blocked_tool_calls,
                        output_error_calls: acc.output_error_calls,
                        warmup: acc.warmup,
                        human_messages: acc.human_messages,
                        interrupts: markers.then_some(acc.interrupts),
                        corrections: acc.corrections,
                        compactions: markers.then_some(acc.compactions),
                        cache_input_tokens: acc.cache.map(|cache| cache.0),
                        cache_read_tokens: acc.cache.map(|cache| cache.1),
                        median_autonomy_seconds: median(&mut acc.spans),
                        turn_time: turn_time.remove(&name),
                        person_wait: PersonWait::from_waits(acc.person_waits),
                        file_reads: file_reads.remove(&name),
                    })
                })
                .collect::<Result<Vec<_>>>()?,
        };
        Ok(metrics)
    }
}

type Tx<'a> = rusqlite::Transaction<'a>;

fn read_sessions(
    transaction: &Tx<'_>,
    bounds: &Bounds,
    harnesses: &mut BTreeMap<String, HarnessAccumulator>,
) -> Result<()> {
    let mut statement = transaction
        .prepare(
            "SELECT s.harness, count(*),
                    sum(NOT EXISTS (SELECT 1 FROM tool_calls t WHERE t.session_id = s.session_id)
                        AND (SELECT count(*) FROM messages m
                             WHERE m.session_id = s.session_id AND m.role = 'user') <= 1)
             FROM sessions s
             WHERE s.started_at_epoch >= ?1 AND s.started_at_epoch < ?2 AND (?3 IS NULL OR s.harness = ?3)
             GROUP BY s.harness",
        )
        .map_err(|error| sqlite_error("prepare metrics sessions", &error))?;
    let rows = statement
        .query_map(bounds.params(), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|error| sqlite_error("query metrics sessions", &error))?;
    for row in rows {
        let (harness, sessions, one_shot) =
            row.map_err(|error| sqlite_error("read metrics sessions", &error))?;
        let entry = harnesses.entry(harness).or_default();
        entry.sessions = count(sessions);
        entry.one_shot_sessions = count(one_shot);
    }
    Ok(())
}

/// Per-call facts gathered in one pass over the window's calls.
#[derive(Default)]
struct CallTally {
    /// Warm-up curve per project identity.
    projects: BTreeMap<Option<String>, WarmupCurve>,
    /// Agent failures per shell program, by native tool name.
    failing_programs: BTreeMap<String, BTreeMap<String, u64>>,
    /// Calls per MCP server.
    servers: BTreeMap<String, ServerTally>,
    /// Calls per skill.
    skills: BTreeMap<String, u64>,
    /// Agent failures per kind, with the tool and output of the first one.
    failure_kinds: BTreeMap<String, (u64, String, String)>,
    /// Finished calls per session.
    session_calls: HashMap<String, u64>,
}

/// Whether a session made a call in the window.
pub(super) const CALLED_IN_WINDOW_SQL: &str = "EXISTS (
    SELECT 1 FROM tool_calls w WHERE w.session_id = s.session_id
        AND w.started_at_epoch >= ?1 AND w.started_at_epoch < ?2)";

/// Every call of the window in session order, with the facts `read_calls` tallies. The
/// calls those sessions made before the window come too, marked: they say how far into
/// its session a call is.
fn calls_sql() -> String {
    format!(
            "SELECT s.harness, s.session_id, s.project_id, t.native_tool_call_id, t.tool_name,
                    t.skill_name, t.state, {blocked}, {output_error},
                    CASE WHEN t.tool_name IN ({shell}) THEN substr({COMMAND_SQL}, 1, {COMMAND_PREFIX_CHARS}) END,
                    CASE WHEN t.state = 'failed' THEN {kind} END,
                    CASE WHEN t.state = 'failed' THEN substr({OUTPUT_TEXT_SQL}, 1, {FAILURE_OUTPUT_CHARS}) END,
                    CASE WHEN s.harness = 'antigravity' AND t.tool_name = 'call_mcp_tool'
                         THEN json_extract(t.input_json, '$.ServerName') END,
                    CASE WHEN s.harness = 'opencode' AND t.tool_name = 'skill'
                         THEN json_extract(t.input_json, '$.name') END,
                    CASE WHEN s.harness <> 'claude_code' AND instr(t.input_json, 'SKILL.md') > 0
                         THEN t.input_json END,
                    t.started_at_epoch, t.started_at, t.started_at_epoch < ?1
             FROM sessions s CROSS JOIN tool_calls t
             WHERE t.session_id = s.session_id AND t.started_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3) AND {CALLED_IN_WINDOW_SQL}
             ORDER BY s.started_at_epoch, s.session_id, t.started_at_epoch, t.tool_call_id",
            blocked = blocked_sql(),
            output_error = output_error_sql(),
            shell = shell_tools_sql(),
            kind = failure_kind_sql(),
        )
}

/// How far into its session the walk over calls is.
#[derive(Default)]
struct SessionPlace {
    session: String,
    finished: usize,
    programs: BTreeSet<String>,
}

impl SessionPlace {
    /// Moves past one finished call. Returns whether it was among the session's first
    /// and, for a shell call, whether its program was new to the session.
    fn advance(&mut self, session: &str, program: Option<&String>) -> (bool, Option<bool>) {
        if self.session != session {
            *self = Self {
                session: session.to_owned(),
                ..Self::default()
            };
        }
        self.finished += 1;
        (
            self.finished <= WARMUP_CALLS,
            program.map(|program| self.programs.insert(program.clone())),
        )
    }
}

/// Walks every call in session order: outcome counts and the warm-up curve per
/// harness, plus the per-project, per-program, per-server and per-skill tallies.
fn read_calls(
    transaction: &Tx<'_>,
    bounds: &Bounds,
    opencode_servers: &[String],
    harnesses: &mut BTreeMap<String, HarnessAccumulator>,
) -> Result<CallTally> {
    let mut statement = transaction
        .prepare(&calls_sql())
        .map_err(|error| sqlite_error("prepare metrics calls", &error))?;
    let mut rows = statement
        .query(bounds.params())
        .map_err(|error| sqlite_error("query metrics calls", &error))?;
    let mut tally = CallTally::default();
    let mut forks = Forks::default();
    let mut place = SessionPlace::default();
    while let Some(row) = rows
        .next()
        .map_err(|error| sqlite_error("read metrics calls", &error))?
    {
        let field = |error| sqlite_error("read metrics call field", &error);
        let harness = row.get::<_, String>(0).map_err(field)?;
        let session_id = row.get::<_, String>(1).map_err(field)?;
        let project = row.get::<_, Option<String>>(2).map_err(field)?;
        if !forks.keeps(&harness, &session_id, row.get(3).map_err(field)?) {
            continue;
        }
        let tool = row.get::<_, String>(4).map_err(field)?;
        let skill = row.get::<_, Option<String>>(5).map_err(field)?;
        let state = row.get::<_, String>(6).map_err(field)?;
        let blocked = row.get::<_, bool>(7).map_err(field)?;
        let output_error = row.get::<_, bool>(8).map_err(field)?;
        let command = row.get::<_, Option<String>>(9).map_err(field)?;
        let kind = row.get::<_, Option<String>>(10).map_err(field)?;
        let output = row.get::<_, Option<String>>(11).map_err(field)?;
        let antigravity_server = row.get::<_, Option<String>>(12).map_err(field)?;
        let opencode_skill = row.get::<_, Option<String>>(13).map_err(field)?;
        let skill_read = row.get::<_, Option<String>>(14).map_err(field)?;
        let failed = state == "failed";
        let finished = failed || state == "succeeded";
        let program = command.as_deref().and_then(command_program);
        if row.get::<_, bool>(17).map_err(field)? {
            if finished {
                place.advance(&session_id, program.as_ref());
            }
            continue;
        }
        let read = skill_read.as_deref().map(skills_read).unwrap_or_default();
        for skill in skill.into_iter().chain(opencode_skill).chain(read) {
            *tally.skills.entry(skill).or_default() += 1;
        }
        let server = match harness.as_str() {
            "antigravity" => antigravity_server,
            "opencode" => opencode_server(&tool, opencode_servers).map(str::to_owned),
            _ => mcp_server(&tool).map(str::to_owned),
        };
        if let Some(server) = server {
            let at = (row.get(15).map_err(field)?, row.get(16).map_err(field)?);
            let entry = tally.servers.entry(server).or_default();
            entry.record(&state, blocked, at);
        }
        if !finished {
            continue;
        }
        let (early, first_use) = place.advance(&session_id, program.as_ref());
        if let Some(program) = program
            && failed
            && !blocked
        {
            *tally
                .failing_programs
                .entry(program)
                .or_default()
                .entry(tool.clone())
                .or_default() += 1;
        }
        let failure = failed && !blocked;
        if failure && let Some(kind) = kind {
            tally
                .failure_kinds
                .entry(kind)
                .or_insert_with(|| (0, tool.clone(), output.unwrap_or_default()))
                .0 += 1;
        }
        *tally.session_calls.entry(session_id).or_default() += 1;
        let entry = harnesses.entry(harness).or_default();
        entry.finished_tool_calls += 1;
        entry.failed_tool_calls += u64::from(failed);
        entry.blocked_tool_calls += u64::from(blocked);
        entry.output_error_calls += u64::from(output_error);
        entry.warmup.record(early, first_use, failure);
        tally
            .projects
            .entry(project)
            .or_default()
            .record(early, first_use, failure);
    }
    Ok(tally)
}

/// The agent's work after one human message.
struct OpenSpan {
    session: String,
    harness: String,
    project: Option<String>,
    /// When the person wrote.
    asked: i64,
    /// Last reply or tool call since then.
    replied: Option<i64>,
}

impl OpenSpan {
    /// Records how long the agent worked and, when the person wrote again at `next`,
    /// how long it then waited. Returns the wait if it counts as time lost.
    fn close(
        self,
        next: Option<i64>,
        harnesses: &mut BTreeMap<String, HarnessAccumulator>,
    ) -> Option<(Option<String>, u64)> {
        let replied = self.replied?;
        let entry = harnesses.entry(self.harness).or_default();
        entry.spans.push(count(replied - self.asked));
        let next = next.filter(|_| replied - self.asked >= WAITED_AFTER_SECONDS)?;
        let wait = count(next - replied);
        entry.person_waits.push(wait);
        (wait <= PERSON_WAIT_LIMIT_SECONDS).then_some((self.project, wait))
    }
}

/// Classifies user messages, and measures how long the agent keeps replying or calling
/// tools after each human one and then waits for the next. Returns the waits by project.
fn read_messages(
    transaction: &Tx<'_>,
    bounds: &Bounds,
    harnesses: &mut BTreeMap<String, HarnessAccumulator>,
) -> Result<BTreeMap<Option<String>, u64>> {
    let mut statement = transaction
        .prepare(&format!(
            "SELECT s.session_id, s.harness, m.role, m.created_at_epoch,
                    CASE WHEN m.role = 'user' THEN substr(m.text, 1, {MESSAGE_PREFIX_CHARS}) END,
                    'message ' || m.native_message_id, s.started_at_epoch, m.author, s.project_id
             FROM sessions s CROSS JOIN messages m
             WHERE m.session_id = s.session_id AND m.role IN ('user', 'assistant')
               AND m.created_at_epoch >= ?1 AND m.created_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3)
             UNION ALL
             SELECT s.session_id, s.harness, 'tool', coalesce(t.ended_at_epoch, t.started_at_epoch), NULL,
                    'tool ' || t.native_tool_call_id, s.started_at_epoch, NULL, s.project_id
             FROM sessions s CROSS JOIN tool_calls t
             WHERE t.session_id = s.session_id
               AND t.started_at_epoch >= ?1 AND t.started_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3)
             ORDER BY 7, 1, 4"
        ))
        .map_err(|error| sqlite_error("prepare metrics messages", &error))?;
    let rows = statement
        .query_map(bounds.params(), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })
        .map_err(|error| sqlite_error("query metrics messages", &error))?;
    let mut forks = Forks::default();
    let mut waits = BTreeMap::<Option<String>, u64>::new();
    let mut open: Option<OpenSpan> = None;
    for row in rows {
        let (session, harness, role, at, text, native, author, project) =
            row.map_err(|error| sqlite_error("read metrics messages", &error))?;
        if !forks.keeps(&harness, &session, native) {
            continue;
        }
        if let Some(span) = open.take_if(|span| span.session != session) {
            span.close(None, harnesses);
        }
        // Codex stores no assistant messages, so tool activity also counts as the agent working.
        if role != "user" {
            if let Some(span) = open.as_mut() {
                span.replied = Some(span.replied.map_or(at, |last| last.max(at)));
            }
            continue;
        }
        let text = text.unwrap_or_default();
        let entry = harnesses.entry(harness.clone()).or_default();
        if text.starts_with(CLAUDE_INTERRUPT_PREFIX) {
            entry.interrupts += 1;
        } else if text.starts_with(CLAUDE_COMPACTION_PREFIX) {
            entry.compactions += 1;
        }
        // A slash command is typed, but it asks the harness, not the agent.
        if author.is_some_and(|author| author != "person") || is_machine_message(&text) {
            continue;
        }
        entry.human_messages += 1;
        if is_correction(&text) {
            entry.corrections += 1;
        }
        if let Some((project, wait)) = open.take().and_then(|span| span.close(Some(at), harnesses))
        {
            *waits.entry(project).or_default() += wait;
        }
        open = Some(OpenSpan {
            session,
            harness,
            project,
            asked: at,
            replied: None,
        });
    }
    if let Some(span) = open {
        span.close(None, harnesses);
    }
    Ok(waits)
}

/// What one request reported.
#[derive(Default)]
struct Request {
    model: Option<String>,
    input: Option<u64>,
    output: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
    cost: Option<u64>,
}

/// Requests of one session by native usage key.
type SessionRequests = BTreeMap<String, Request>;

/// The list-price tier of a request with this much input.
pub(super) fn price_tier_sql(input: &str) -> String {
    PRICE_TIERS
        .map(|start| format!("(coalesce({input}, 0) > {start})"))
        .join(" + ")
}

/// Token use of one project while it is being read.
#[derive(Default)]
struct ProjectTokens {
    name: Option<String>,
    path: Option<String>,
    sessions: BTreeSet<String>,
    /// By model and list-price tier.
    models: BTreeMap<(Option<String>, usize), ModelTokens>,
}

impl ProjectTokens {
    fn add(&mut self, request: Request) {
        let input = request.input.unwrap_or(0);
        let tier = PRICE_TIERS.iter().filter(|start| input > **start).count();
        let tokens = self
            .models
            .entry((request.model.clone(), tier))
            .or_insert_with(|| ModelTokens {
                model: request.model,
                ..ModelTokens::default()
            });
        tokens.requests += 1;
        tokens.input_tokens += input;
        tokens.output_tokens += request.output.unwrap_or(0);
        tokens.cache_read_tokens += request.cache_read.unwrap_or(0);
        tokens.cache_write_tokens += request.cache_write.unwrap_or(0);
        if let Some(cost) = request.cost {
            *tokens.provider_cost_micros.get_or_insert(0) += cost;
        }
    }

    fn usage(self) -> ProjectUsage {
        let models = self.models.into_values().collect::<Vec<_>>();
        ProjectUsage {
            project: self.name,
            project_path: self.path,
            sessions: self.sessions.len() as u64,
            input_tokens: models.iter().map(|model| model.input_tokens).sum(),
            output_tokens: models.iter().map(|model| model.output_tokens).sum(),
            provider_cost_micros: models
                .iter()
                .filter_map(|model| model.provider_cost_micros)
                .reduce(|total, cost| total + cost),
            models,
            busy_seconds: None,
            person_wait_seconds: 0,
            warmup: WarmupCurve::default(),
        }
    }
}

/// Token use per project identity.
type ProjectTally = BTreeMap<Option<String>, ProjectTokens>;

/// The largest projects and sessions by tokens, from one pass over token use.
struct UsageRanking {
    /// Largest projects, keyed by project identity.
    projects: Vec<(Option<String>, ProjectUsage)>,
    /// Largest sessions.
    sessions: Vec<SessionUsage>,
}

/// One pass over token use: cache reads within total input per harness, and the
/// largest projects by tokens, keyed by project identity.
fn read_usage(
    transaction: &Tx<'_>,
    bounds: &Bounds,
    harnesses: &mut BTreeMap<String, HarnessAccumulator>,
) -> Result<UsageRanking> {
    let mut statement = transaction
        .prepare(
            "SELECT s.harness, s.session_id, s.project_id, coalesce(p.name, p.path, s.project_id),
                    v.native_usage_key, v.metric, v.value, s.title, v.model, p.path
             FROM sessions s CROSS JOIN usage_values v
             LEFT JOIN projects p ON p.project_id = s.project_id
             WHERE v.session_id = s.session_id
               AND v.occurred_at_epoch >= ?1 AND v.occurred_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3)
             ORDER BY s.started_at_epoch, s.session_id",
        )
        .map_err(|error| sqlite_error("prepare metrics usage", &error))?;
    let mut rows = statement
        .query(bounds.params())
        .map_err(|error| sqlite_error("query metrics usage", &error))?;
    let mut forks = Forks::default();
    let mut projects = ProjectTally::new();
    let mut session = (String::new(), String::new(), None);
    let mut requests = SessionRequests::new();
    let mut session_usage = BTreeMap::<String, SessionUsage>::new();
    // `input_tokens` is total input; cache reads are its breakdown, so only requests
    // that reported both enter the ratio.
    let mut flush = |(harness, _, project): &(String, String, Option<String>),
                     requests: &mut SessionRequests,
                     projects: &mut ProjectTally| {
        for request in std::mem::take(requests).into_values() {
            if let (Some(input), Some(cached)) = (request.input, request.cache_read) {
                let cache = harnesses
                    .entry(harness.clone())
                    .or_default()
                    .cache
                    .get_or_insert((0, 0));
                cache.0 += input;
                cache.1 += cached;
            }
            projects.entry(project.clone()).or_default().add(request);
        }
    };
    while let Some(row) = rows
        .next()
        .map_err(|error| sqlite_error("read metrics usage", &error))?
    {
        let field = |error| sqlite_error("read metrics usage field", &error);
        let harness = row.get::<_, String>(0).map_err(field)?;
        let session_id = row.get::<_, String>(1).map_err(field)?;
        let key = row.get::<_, String>(4).map_err(field)?;
        if !forks.keeps(&harness, &session_id, Some(key.clone())) {
            continue;
        }
        if session.1 != session_id {
            flush(&session, &mut requests, &mut projects);
            let id = row.get::<_, Option<String>>(2).map_err(field)?;
            let project = projects.entry(id.clone()).or_default();
            project.name = row.get(3).map_err(field)?;
            project.path = row.get(9).map_err(field)?;
            project.sessions.insert(session_id.clone());
            session = (harness.clone(), session_id.clone(), id);
        }
        let metric = row.get::<_, String>(5).map_err(field)?;
        let value = count(row.get(6).map_err(field)?);
        let usage = session_entry(
            &mut session_usage,
            session_id,
            &harness,
            row.get(7).map_err(field)?,
            row.get(3).map_err(field)?,
        )?;
        let request = requests.entry(key).or_default();
        request.model = row.get(8).map_err(field)?;
        match metric.as_str() {
            "input_tokens" => {
                usage.input_tokens += value;
                request.input = Some(value);
            }
            "output_tokens" => {
                usage.output_tokens += value;
                request.output = Some(value);
            }
            "cache_read_tokens" => request.cache_read = Some(value),
            "cache_write_tokens" => request.cache_write = Some(value),
            "provider_cost_micros" => request.cost = Some(value),
            _ => {}
        }
    }
    flush(&session, &mut requests, &mut projects);
    Ok(UsageRanking {
        projects: largest_projects(projects),
        sessions: heaviest_sessions(session_usage),
    })
}

/// The usage row of one session, created on its first request.
fn session_entry<'a>(
    sessions: &'a mut BTreeMap<String, SessionUsage>,
    session_id: String,
    harness: &str,
    title: Option<String>,
    project: Option<String>,
) -> Result<&'a mut SessionUsage> {
    Ok(match sessions.entry(session_id.clone()) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => entry.insert(SessionUsage {
            session_id,
            harness: decode_harness(harness)?,
            title,
            project,
            input_tokens: 0,
            output_tokens: 0,
            finished_tool_calls: 0,
        }),
    })
}

/// Projects by total tokens, largest first.
fn largest_projects(projects: ProjectTally) -> Vec<(Option<String>, ProjectUsage)> {
    let mut projects = projects
        .into_iter()
        .map(|(id, tokens)| (id, tokens.usage()))
        .collect::<Vec<_>>();
    projects.sort_by(|(_, a), (_, b)| {
        (b.input_tokens + b.output_tokens)
            .cmp(&(a.input_tokens + a.output_tokens))
            .then_with(|| a.project.cmp(&b.project))
    });
    projects.truncate(MAX_PROJECTS);
    projects
}

/// Sessions by total tokens, largest first.
fn heaviest_sessions(sessions: BTreeMap<String, SessionUsage>) -> Vec<SessionUsage> {
    let mut sessions = sessions.into_values().collect::<Vec<_>>();
    sessions.sort_by(|a, b| {
        (b.input_tokens + b.output_tokens)
            .cmp(&(a.input_tokens + a.output_tokens))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    sessions.truncate(MAX_HEAVIEST_SESSIONS);
    sessions
}

/// Failure kinds, most failures first, each example redacted before it leaves the store.
fn failure_kinds(kinds: BTreeMap<String, (u64, String, String)>) -> Vec<FailureKind> {
    let redactor = Redactor::new().ok();
    let mut kinds = kinds
        .into_iter()
        .map(|(kind, (failures, tool_name, output))| FailureKind {
            kind,
            failures,
            tool_name,
            example: redactor
                .as_ref()
                .filter(|_| !output.is_empty())
                .and_then(|redactor| {
                    redactor
                        .redact_text(RedactionBoundary::ToolOutput, &output)
                        .ok()
                        .map(|redacted| {
                            redacted.value.chars().take(FAILURE_EXAMPLE_CHARS).collect()
                        })
                }),
        })
        .collect::<Vec<_>>();
    kinds.sort_by(|a, b| {
        b.failures
            .cmp(&a.failures)
            .then_with(|| a.kind.cmp(&b.kind))
    });
    kinds
}

/// Programs that failed at least the threshold, most failures first.
fn repeat_failures(programs: BTreeMap<String, BTreeMap<String, u64>>) -> Vec<RepeatFailure> {
    let mut failures = programs
        .into_iter()
        .filter_map(|(program, tools)| {
            let failures = tools.values().sum::<u64>();
            let tool_name = tools
                .into_iter()
                .max_by_key(|(_, calls)| *calls)
                .map(|(tool, _)| tool)?;
            (failures >= REPEAT_FAILURE_THRESHOLD).then_some(RepeatFailure {
                program,
                tool_name,
                failures,
            })
        })
        .collect::<Vec<_>>();
    failures.sort_by(|a, b| {
        b.failures
            .cmp(&a.failures)
            .then_with(|| a.program.cmp(&b.program))
    });
    failures.truncate(MAX_REPEAT_FAILURES);
    failures
}

/// MCP servers with calls, most calls first.
fn mcp_servers(servers: BTreeMap<String, ServerTally>) -> Vec<McpServerMetrics> {
    let mut servers = servers
        .into_iter()
        .map(|(server, tally)| {
            let last = tally.last_success.as_ref().map_or(i64::MIN, |last| last.0);
            McpServerMetrics {
                server,
                calls: tally.calls,
                failed: tally.failed,
                failures_since: tally.failed_at.iter().filter(|at| **at > last).count() as u64,
                last_succeeded_at: tally.last_success.map(|last| last.1),
            }
        })
        .collect::<Vec<_>>();
    servers.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.server.cmp(&b.server)));
    servers
}

/// Installed names that no call used, matching plugin-qualified skill names by suffix.
#[must_use]
pub fn unused_names<'a>(
    installed: impl IntoIterator<Item = &'a str>,
    used: &BTreeSet<String>,
) -> Vec<String> {
    let used = used
        .iter()
        .map(|name| native_name(name.rsplit(':').next().unwrap_or(name)))
        .collect::<BTreeSet<_>>();
    installed
        .into_iter()
        .filter(|name| !used.contains(&native_name(name)))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
#[path = "store_metrics_tests.rs"]
mod tests;
