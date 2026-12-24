//! Native Cutokyo CLI. The npm package installs this binary; there is no
//! TypeScript command implementation.

mod bundle;
mod encryption;
mod inventory;
mod logging;
mod output;
mod render;
mod sync;

use std::{
    fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use clap::{Args, CommandFactory as _, Parser, Subcommand, error::ErrorKind};
use cutokyo_core::app::{
    Application, DoctorOutcome, HistoryImportOptions, HistoryRefresh, HistoryRoots, LockOwner,
    RetentionOverride, RuntimePaths, SessionSearch, SettingsOverrides, session_markdown,
};
use cutokyo_domain::{
    CaptureChannel, Confidence, ContractError, Coverage, CoverageState, ErrorCode, Harness,
    NativeIdentity, ObservationId, RawObservation, RetentionPatch, SettingsPatch, SourceProvenance,
    Timestamp,
};
use output::{errln, out, outln};
use serde::Serialize;
use serde_json::{Value, json};
use tracing::{error, info, info_span, warn};

const JSON_SCHEMA_VERSION: &str = "1.0.0";
const STDIN_MAX_BYTES: u64 = 8 * 1024 * 1024;
const RETENTION_PLAN_MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Parser)]
#[command(
    version,
    name = "cutokyo",
    about = "Local session observability and control for coding agents",
    arg_required_else_help = false
)]
struct Cli {
    /// Emit stable machine-readable output.
    #[arg(long, global = true)]
    json: bool,
    /// Override the one user configuration file.
    #[arg(long, global = true, value_name = "PATH")]
    config_file: Option<PathBuf>,
    /// Override the platform-native private data directory.
    #[arg(long, global = true, value_name = "PATH")]
    data_dir: Option<PathBuf>,
    /// Override proxy consent for this invocation only.
    #[arg(long, global = true, value_parser = clap::value_parser!(bool))]
    proxy_enabled: Option<bool>,
    /// Override read-only search MCP exposure for this invocation only.
    #[arg(long, global = true, value_parser = clap::value_parser!(bool))]
    search_mcp_enabled: Option<bool>,
    /// Override retention for this invocation (`keep` or days).
    #[arg(long, global = true, value_name = "KEEP_OR_DAYS")]
    retention_days: Option<String>,
    /// Override the extra Claude MCP file for this invocation (empty for none).
    #[arg(long, global = true, value_name = "PATH")]
    claude_mcp_config: Option<String>,
    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Preview or apply private local setup.
    Setup {
        /// Show every planned action without mutating files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove only Cutokyo-owned setup entries; history is preserved.
    Uninstall,
    /// Search, inspect, resume, and deliberately delete sessions.
    Sessions {
        #[command(subcommand)]
        command: SessionsCommand,
    },
    /// Import past sessions from each harness's own local history (read-only).
    History {
        #[command(subcommand)]
        command: HistoryCommand,
    },
    /// Discover and manage native skills, hooks, MCP, plugins and instructions.
    Inventory {
        /// Add a native project root to every inventory operation.
        #[arg(long, global = true)]
        project: Option<PathBuf>,
        #[command(subcommand)]
        command: inventory::InventoryCommand,
    },
    /// Make MCP servers, skills and instruction files match across all harnesses.
    Sync(sync::Arguments),
    /// Preview or apply a stable retention plan.
    Retention {
        #[command(subcommand)]
        command: RetentionCommand,
    },
    /// Inspect or change non-secret configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Preview, install, recover or remove one native capture integration.
    CaptureSetup {
        #[arg(long, value_parser = ["claude_code", "codex", "opencode", "antigravity"])]
        harness: String,
        /// Inspect only. No file or directory is created.
        #[arg(long)]
        dry_run: bool,
        /// Follow interrupted durable intent, including cleanup intent.
        #[arg(long, conflicts_with = "uninstall")]
        recover: bool,
        /// Remove only owned capture entries, preserving unrelated native config.
        #[arg(long)]
        uninstall: bool,
    },
    /// Receive a documented native hook payload. Capture failure never blocks the harness.
    NativeHook {
        #[arg(long, value_parser = ["claude_code", "codex", "opencode", "antigravity"])]
        harness: String,
        #[arg(long)]
        version: String,
        #[arg(long)]
        cutokyo_owner: Option<String>,
        #[arg(long)]
        event: Option<String>,
    },
    /// Internal visible-terminal helper. Refuses stdin/stdout without a real TTY.
    #[command(hide = true)]
    ResumeTerminal {
        #[arg(long)]
        request: PathBuf,
    },
    /// Accept one raw observation from stdin and atomically spool it.
    Hook,
    /// Inspect or acknowledge atomic spool state.
    Spool {
        #[command(subcommand)]
        command: SpoolCommand,
    },
    /// Drain one finite snapshot of atomic spool entries.
    Drain,
    /// Verify or list external plugins.
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
    },
    /// Serve and control the read-only Cutokyo MCP surface.
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
    /// Diagnose liveness, readiness, storage, harnesses, plugins, and config.
    Doctor,
    /// Preview or create a content-free diagnostic archive.
    Bundle(BundleArgs),
    /// Create one private local-history backup (default: data-dir/backups).
    Backup {
        /// Optional new backup directory. Existing locations are never overwritten.
        #[arg(value_name = "DIRECTORY")]
        destination: Option<PathBuf>,
    },
    /// Verify and preview a backup, or restore it with explicit confirmation.
    Restore {
        /// Backup directory created by Cutokyo.
        #[arg(value_name = "DIRECTORY")]
        backup: PathBuf,
        /// Replace current local history, retaining a verified recovery copy.
        #[arg(long)]
        confirm: bool,
    },
    /// Encrypt history behind a passkey that opens it for 24 hours. Off by default.
    Encryption {
        #[command(subcommand)]
        command: encryption::EncryptionCommand,
    },
    /// Print the complete application contract snapshot.
    Contract,
    /// Print app and persisted contract versions.
    Version,
}

#[derive(Debug, Subcommand)]
enum HistoryCommand {
    /// Read each harness's own session storage (never modified) into local history.
    /// Re-running is idempotent and only reads what changed.
    Import {
        /// Limit to one harness; repeat for several. Default: all of them.
        #[arg(long, value_parser = ["claude_code", "codex", "opencode", "antigravity"])]
        harness: Vec<String>,
        /// Bring back sessions you deleted earlier. Without this they stay deleted.
        #[arg(long)]
        restore_deleted: bool,
        /// Stop after this many seconds and report what remains. Default: run to completion.
        #[arg(long, value_name = "SECONDS")]
        max_seconds: Option<u64>,
    },
    /// Show the latest import report and per-source coverage without reading native files.
    Status,
}

#[derive(Debug, Subcommand)]
enum SessionsCommand {
    /// List recent sessions.
    List(Box<SearchArgs>),
    /// Search stored session metadata and transcript with exact filters.
    Search(Box<SearchArgs>),
    /// Show one exact session and attributable usage.
    Show { session_id: String },
    /// Print one session as Markdown, with its secrets filtered out.
    Export { session_id: String },
    /// Preview or explicitly execute the exact native resume target.
    Resume {
        session_id: String,
        /// Launch the recorded harness target. Omit to preview only.
        #[arg(long)]
        execute: bool,
    },
    /// Preview one-session deletion; confirmation must repeat the ID.
    Delete {
        session_id: String,
        /// Also delete the copy kept by the agent that recorded it.
        #[arg(long)]
        everywhere: bool,
        #[arg(long, value_name = "SESSION_ID")]
        confirm_session: Option<String>,
    },
    /// Preview or delete all local history with an exact phrase.
    DeleteAll {
        #[arg(long, value_name = "PHRASE")]
        confirm: Option<String>,
    },
}

#[derive(Clone, Debug, Default, Args)]
struct SearchArgs {
    /// Literal words in session metadata and transcript. FTS operators are not accepted.
    #[arg(value_name = "WORDS")]
    words: Vec<String>,
    /// The same words as one option.
    #[arg(long, conflicts_with = "words")]
    query: Option<String>,
    /// Match consecutive words instead of all terms.
    #[arg(long)]
    phrase: bool,
    /// Sort matching sessions by weighted relevance or start time.
    #[arg(long, default_value = "relevance", value_parser = ["relevance", "newest"])]
    sort: String,
    /// Skip this many matches. Page size is bounded, history is not.
    #[arg(long, default_value_t = 0)]
    offset: u32,
    /// Return an exact total, page metadata, matches, and observed facets.
    #[arg(long)]
    page: bool,
    /// Project folder name or full path, matched exactly.
    #[arg(long)]
    project: Option<String>,
    /// Git branch recorded for the session, exact name such as `main`.
    #[arg(long)]
    branch: Option<String>,
    /// Coding agent that recorded the session.
    #[arg(long, value_parser = ["claude_code", "claude", "codex", "opencode", "antigravity"])]
    harness: Option<String>,
    /// App the session was started in.
    #[arg(long, value_parser = ["terminal", "t3_code", "claude_desktop"])]
    opened_in: Option<String>,
    /// Sessions started at or after this time, such as 2026-12-01T00:00:00Z.
    #[arg(long)]
    from: Option<String>,
    /// Sessions started before this time, such as 2027-01-01T00:00:00Z.
    #[arg(long)]
    until: Option<String>,
    /// Sessions that used this tool, exact name such as `Bash`.
    #[arg(long)]
    tool: Option<String>,
    /// Sessions that used this skill, exact name.
    #[arg(long)]
    skill: Option<String>,
    /// Sessions that ran this subagent, exact name such as `Explore`.
    #[arg(long)]
    agent: Option<String>,
    /// Most sessions to return, up to 500.
    #[arg(long, default_value_t = 50)]
    limit: u32,
    /// Deterministic integration fixture (`all` only).
    #[arg(long, hide = true, value_parser = ["all"])]
    fixture: Option<String>,
}

#[derive(Debug, Subcommand)]
enum RetentionCommand {
    /// Select exact sessions without deleting them.
    Preview {
        #[arg(long)]
        days: u32,
        /// Persist the signed-by-digest plan for a later apply.
        #[arg(long, value_name = "PATH")]
        write_plan: Option<PathBuf>,
    },
    /// Apply exactly a prior preview and matching digest.
    Apply {
        #[arg(long, value_name = "PATH")]
        plan: PathBuf,
        #[arg(long, value_name = "SHA256")]
        confirm_digest: String,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Get one effective value.
    Get {
        key: String,
        #[arg(long)]
        show_origin: bool,
    },
    /// Atomically set one non-secret value in the user file.
    Set { key: String, value: String },
    /// List every effective value and optionally its full precedence trace.
    List {
        #[arg(long)]
        show_origin: bool,
    },
}

#[derive(Debug, Subcommand)]
enum SpoolCommand {
    /// Show pending entries and cap state without opening SQLite.
    Status,
    /// Explicitly remove a reviewed quarantine and update persisted health.
    Acknowledge { entry_key: String },
}

#[derive(Debug, Subcommand)]
enum PluginCommand {
    /// Execute the bounded runtime verifier over a plugin directory.
    Verify { path: PathBuf },
    /// List configured plugin manifests.
    List,
}

#[derive(Debug, Subcommand)]
enum McpCommand {
    /// Serve read-only JSON-RPC over stdin/stdout.
    Serve {
        /// Handle one request and exit (for health checks).
        #[arg(long)]
        once: bool,
    },
    /// Print the read-only tool manifest.
    Manifest,
    /// Show effective MCP exposure state.
    List,
    /// Enable the read-only search MCP in the user file.
    Enable,
    /// Disable the read-only search MCP in the user file.
    Disable,
}

#[derive(Debug, Args)]
struct BundleArgs {
    /// Create the previewed archive at this path. Omit for preview only.
    #[arg(long, value_name = "PATH")]
    output: Option<PathBuf>,
    /// Include the bounded crash record after explicit opt-in.
    #[arg(long)]
    include_crash: bool,
    /// Remove the crash record only after a successful explicit bundle.
    #[arg(long, requires = "output", requires = "include_crash")]
    clear_crash: bool,
}

#[derive(Debug)]
struct CommandSuccess {
    command: &'static str,
    data: Value,
    exit: u8,
    render: bool,
    /// Extra line for people, never part of `--json`.
    note: Option<String>,
}

#[derive(Serialize)]
struct JsonSuccess<'a> {
    schema_version: &'static str,
    command: &'a str,
    ok: bool,
    data: &'a Value,
    meta: JsonMeta,
}

#[derive(Serialize)]
struct JsonFailure<'a> {
    schema_version: &'static str,
    command: &'a str,
    ok: bool,
    error: &'a ContractError,
    meta: JsonMeta,
}

#[derive(Serialize)]
struct JsonMeta {
    app_version: &'static str,
    pending_crash_record: bool,
}

fn main() -> ExitCode {
    let json_requested = std::env::args_os().any(|argument| argument == "--json");
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let success = matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            );
            if success || !json_requested {
                let _printed = error.print();
                return if success {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(64)
                };
            }
            let failure = ContractError::new(ErrorCode::InvalidInput, "invalid command line")
                .at_field(
                    "cli",
                    "a supported command shape; run --help",
                    format!("{:?}", error.kind()),
                );
            return render_failure("usage", &failure, true, false);
        }
    };
    if cli.command.is_none() && !cli.json {
        let mut command = Cli::command();
        if command.print_long_help().is_err() {
            return ExitCode::from(70);
        }
        outln!();
        return ExitCode::SUCCESS;
    }
    let app = Application::new();
    let paths = match app.runtime_paths(cli.config_file.clone(), cli.data_dir.clone()) {
        Ok(paths) => paths,
        Err(error) => return render_failure("startup", &error, cli.json, false),
    };
    // The CLI records every panic and replaces the default hook so the panic
    // payload (which may carry prompts, paths or credentials) never reaches stderr.
    cutokyo_core::crash::install_panic_hook(
        paths.crash_file.clone(),
        || true,
        cutokyo_core::crash::PreviousHook::Replace,
    );
    let pending_crash = cutokyo_core::crash::pending_crash(&paths.crash_file);
    let log_guard = initialize_logging(&paths, cli.json, cli.command.as_ref());
    if run_internal_test_probe(log_guard.as_ref()) {
        return ExitCode::from(70);
    }
    let overrides = match parse_overrides(&cli) {
        Ok(overrides) => overrides,
        Err(error) => return render_failure("startup", &error, cli.json, pending_crash),
    };

    offer_pending_crash(&paths, cli.json, cli.command.as_ref());
    let command_name = command_name(cli.command.as_ref());
    info!(
        command = command_name,
        status = "started",
        "command lifecycle"
    );
    refresh_agent_cli(&paths, cli.command.as_ref());
    // Decided before the command runs, which may itself create or finish the installation.
    let registers_search = may_register_search(cli.command.as_ref())
        && search_registration_due(
            &app,
            &paths,
            &overrides,
            matches!(cli.command, Some(CliCommand::Setup { .. })),
        );
    let outcome = run(&app, &paths, &overrides, cli.command);
    if registers_search && outcome.is_ok() {
        register_search(&app, &paths, &overrides, cli.json);
    }
    let exit = match outcome {
        Ok(success) => {
            info!(
                command = success.command,
                status = "finished",
                "command lifecycle"
            );
            if success.render {
                render_success(&success, cli.json, pending_crash)
            } else {
                ExitCode::from(success.exit)
            }
        }
        Err(error_value) => {
            error!(
                command = command_name,
                status = "failed",
                error_code = ?error_value.code,
                "command lifecycle"
            );
            render_failure(command_name, &error_value, cli.json, pending_crash)
        }
    };
    if let Some(guard) = log_guard {
        guard.flush();
    }
    exit
}

/// Keeps the `cutokyo` that agents run from staying on an older release after an update
/// that replaced only this one. Runs first: the command may migrate history, which the
/// older release then refuses to read.
fn refresh_agent_cli(paths: &RuntimePaths, command: Option<&CliCommand>) {
    if leaves_no_files(command) || matches!(command, None | Some(CliCommand::Hook)) {
        return;
    }
    let refreshed = std::env::current_exe().and_then(|executable| {
        cutokyo_core::executables::refresh_older_cli(&executable, &paths.data_dir)
    });
    match refreshed {
        Ok(true) => info!(status = "refreshed", "agents run this release now"),
        Ok(false) => {}
        Err(error) => errln!(
            "cutokyo: agents still run an older Cutokyo, which could not be replaced ({error}). Run `cutokyo capture-setup --harness <name>` to try again."
        ),
    }
}

/// Whether these paths hold the history agents should search. Each agent holds one search
/// entry, so a test or a second history must not take it over: the history the entries
/// already name wins, and before there are any, the default one.
fn agents_search_here(app: &Application, paths: &RuntimePaths) -> bool {
    let Ok(roots) = inventory_roots() else {
        return false;
    };
    let named = app.search_mcp_data_dirs(&roots);
    if !named.is_empty() {
        return named.iter().all(|directory| *directory == paths.data_dir);
    }
    ["CUTOKYO_CONFIG_FILE", "CUTOKYO_DATA_DIR"]
        .iter()
        .all(|name| std::env::var_os(name).is_none())
        && app.runtime_paths(None, None).is_ok_and(|default| {
            default.config_file == paths.config_file && default.data_dir == paths.data_dir
        })
}

fn search_registration_due(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    setup: bool,
) -> bool {
    app.search_registration_due(paths, setup)
        && agents_search_here(app, paths)
        && app
            .resolve_settings(paths, overrides)
            .is_ok_and(|resolved| resolved.settings.search_mcp_enabled)
}

/// `mcp` and `uninstall` manage the registration themselves, and agents run `hook` and
/// `mcp serve`.
const fn may_register_search(command: Option<&CliCommand>) -> bool {
    !leaves_no_files(command)
        && !matches!(
            command,
            None | Some(CliCommand::Hook | CliCommand::Uninstall | CliCommand::Mcp { .. })
        )
}

/// The first command of a new release registers Cutokyo search in every detected agent,
/// as the desktop app does when it starts. A failure never fails the command: it is
/// reported and tried again by the next one.
fn register_search(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    json: bool,
) {
    // Asked again because the command may have turned Agent search off.
    if !search_registration_due(app, paths, overrides, true) {
        return;
    }
    let problem = match reconcile_search_mcp(app, paths, true) {
        Ok(notices) if notices.is_empty() => None,
        Ok(notices) => Some(notices.join("; ")),
        Err(error) => Some(error.message),
    };
    if let Some(problem) = problem {
        errln!(
            "cutokyo: search could not be registered in every agent ({problem}). The next command tries again; `cutokyo mcp disable` turns it off."
        );
    } else {
        info!(status = "registered", "agents have Cutokyo search");
        if !json {
            errln!(
                "cutokyo: your agents can search your history. Restart open ones; `cutokyo mcp disable` turns it off."
            );
        }
    }
}

/// Previews promise to write nothing, and helpers inside an agent's session stay quiet.
const fn leaves_no_files(command: Option<&CliCommand>) -> bool {
    matches!(
        command,
        Some(
            CliCommand::Setup { dry_run: true }
                | CliCommand::CaptureSetup { dry_run: true, .. }
                | CliCommand::NativeHook { .. }
                | CliCommand::ResumeTerminal { .. }
        )
    )
}

fn initialize_logging(
    paths: &RuntimePaths,
    json: bool,
    command: Option<&CliCommand>,
) -> Option<logging::LogGuard> {
    if leaves_no_files(command) {
        return None;
    }
    match logging::initialize(paths) {
        Ok(guard) => Some(guard),
        Err(log_error) => {
            if !json {
                errln!(
                    "cutokyo: logging is unavailable; continuing without file logs ({log_error})"
                );
            }
            None
        }
    }
}

fn offer_pending_crash(paths: &RuntimePaths, json: bool, command: Option<&CliCommand>) {
    if let Some(notice) =
        logging::pending_crash_notice(paths, json, matches!(command, Some(CliCommand::Bundle(_))))
    {
        errln!("{notice}");
    }
}

#[cfg(debug_assertions)]
fn run_internal_test_probe(log_guard: Option<&logging::LogGuard>) -> bool {
    if let Ok(private) = std::env::var("CUTOKYO_INTERNAL_TEST_LOG_PRIVATE") {
        info!(
            command = "c16_sanitized_fixture",
            status = "finished",
            source_detail = %private,
            "private test field must not reach the source log"
        );
    }
    if std::env::var_os("CUTOKYO_INTERNAL_TEST_LOG_OVERSIZED").is_some() {
        info!(
            command = "c16_oversized_command_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            status = "c16_oversized_status_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            error_code = "c16_oversized_error_ccccccccccccccccccccccccccccccccccccccccc",
            attempted = u64::MAX,
            "bounded writer oversized-event fixture"
        );
    }
    let Some(payload) = std::env::var_os("CUTOKYO_INTERNAL_TEST_PANIC_PAYLOAD") else {
        return false;
    };
    let thread_name = std::env::var("CUTOKYO_INTERNAL_TEST_PANIC_THREAD")
        .unwrap_or_else(|_| "controlled-panic".to_owned());
    let Ok(thread) = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let should_panic = std::hint::black_box(true);
            assert!(!should_panic, "{}", payload.display());
        })
    else {
        return false;
    };
    let _panic = thread.join();
    if let Some(guard) = log_guard {
        guard.flush();
    }
    true
}

#[cfg(not(debug_assertions))]
const fn run_internal_test_probe(_log_guard: Option<&logging::LogGuard>) -> bool {
    false
}

#[cfg(debug_assertions)]
fn replace_crash_before_clear_for_internal_test(paths: &RuntimePaths) -> Result<(), String> {
    if std::env::var_os("CUTOKYO_INTERNAL_TEST_REPLACE_CRASH_BEFORE_CLEAR").is_none() {
        return Ok(());
    }
    fs::write(
        &paths.crash_file,
        concat!(
            "{\"schema_version\":1,\"app_version\":\"0.1.0\",",
            "\"pid\":4242,\"thread\":\"named\",",
            "\"location_file\":\"replacement.rs\",\"location_line\":1,",
            "\"category\":\"panic\"}\n"
        ),
    )
    .map_err(|error| format!("replace crash record for internal receipt test: {error}"))
}

#[cfg(not(debug_assertions))]
const fn replace_crash_before_clear_for_internal_test(_paths: &RuntimePaths) -> Result<(), String> {
    Ok(())
}

fn run(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    command: Option<CliCommand>,
) -> Result<CommandSuccess, ContractError> {
    match command {
        None => Ok(success(
            "help",
            json!({
                "summary": "Cutokyo is alive; run `cutokyo doctor` for product readiness.",
                "process_liveness": true,
                "product_readiness": "not_checked"
            }),
        )),
        Some(CliCommand::Setup { dry_run }) => setup(app, paths, overrides, dry_run),
        Some(CliCommand::Uninstall) => uninstall(app, paths),
        Some(CliCommand::Sessions { command }) => sessions(app, paths, command),
        Some(CliCommand::History { command }) => history(app, paths, command),
        Some(CliCommand::Sync(arguments)) => sync::run(app, paths, arguments),
        Some(CliCommand::Inventory { project, command }) => {
            let settings = app.resolve_settings(paths, overrides)?.settings;
            let extra = settings.claude_mcp_config.as_deref();
            inventory::run(app, paths, extra, project.as_ref(), command)
        }
        Some(CliCommand::Retention { command }) => retention(app, paths, command),
        Some(CliCommand::Config { command }) => config(app, paths, overrides, command),
        Some(CliCommand::CaptureSetup {
            harness,
            dry_run,
            recover,
            uninstall,
        }) => capture_setup(app, paths, &harness, dry_run, recover, uninstall),
        Some(CliCommand::NativeHook {
            harness,
            version,
            cutokyo_owner: _,
            event: _,
        }) => Ok(native_hook(app, paths, &harness, &version)),
        Some(CliCommand::ResumeTerminal { request }) => resume_terminal(app, &request),
        Some(CliCommand::Hook) => hook(app, paths),
        Some(CliCommand::Spool { command }) => spool(app, paths, command),
        Some(CliCommand::Drain) => drain(app, paths),
        Some(CliCommand::Plugin { command }) => plugin(app, paths, command),
        Some(CliCommand::Mcp { command }) => mcp(app, paths, overrides, &command),
        Some(CliCommand::Doctor) => {
            let report = app.doctor(paths, overrides);
            let exit = match report.outcome {
                DoctorOutcome::Healthy => 0,
                DoctorOutcome::CapabilityUnavailable => 69,
                DoctorOutcome::Unhealthy => 78,
            };
            let data = to_value(&report)?;
            Ok(CommandSuccess {
                command: "doctor",
                data,
                exit,
                render: true,
                note: None,
            })
        }
        Some(CliCommand::Bundle(arguments)) => bundle_command(app, paths, overrides, arguments),
        Some(CliCommand::Backup { destination }) => {
            let owner = LockOwner::current("cli", None)?;
            let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
            let backup = core.create_backup(destination.as_deref())?;
            json_success("backup", &backup)
        }
        Some(CliCommand::Restore { backup, confirm }) => {
            let owner = LockOwner::current("cli", None)?;
            let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
            let plan = core.preview_backup_restore(&backup)?;
            if !confirm {
                return json_success(
                    "restore",
                    &json!({
                        "confirmed": false,
                        "backup": plan.backup,
                        "currentSessionCount": plan.current_session_count,
                        "detail": "History has not been changed. Use --confirm to restore this verified backup; current history will be retained in a recovery copy."
                    }),
                );
            }
            let receipt = core.restore_backup(&plan)?;
            json_success(
                "restore",
                &json!({
                    "recoveryPath": receipt.previous_backup.parent().ok_or_else(|| ContractError::new(ErrorCode::Internal, "Retained recovery directory is unavailable."))?,
                    "restoredSessionCount": receipt.restored_session_count,
                    "integrityResult": receipt.integrity_result,
                    "scope": plan.backup.scope,
                }),
            )
        }
        Some(CliCommand::Encryption { command }) => encryption::run(app, paths, command),
        Some(CliCommand::Contract) => json_success("contract", &app.contract_snapshot()),
        Some(CliCommand::Version) => json_success(
            "version",
            &json!({
                "app_version": env!("CARGO_PKG_VERSION"),
                "contract": app.contract_snapshot(),
                "structured_cli_schema": JSON_SCHEMA_VERSION
            }),
        ),
    }
}

/// Previews, or deletes when confirmed, one session here and optionally in its agent.
fn delete_session(
    app: &Application,
    paths: &RuntimePaths,
    session_id: &str,
    everywhere: bool,
    confirm_session: Option<&str>,
) -> Result<CommandSuccess, ContractError> {
    let queries = app.open_read_only(&paths.database_file)?;
    let session = queries
        .session(session_id)?
        .ok_or_else(|| ContractError::new(ErrorCode::NotFound, "session was not found"))?;
    let native = if everywhere {
        let roots = HistoryRoots::discover()?;
        Some((app.native_copy(&session, &roots), roots))
    } else {
        None
    };
    if confirm_session.is_none() {
        return json_success(
            "sessions.delete",
            &json!({
                "preview": true,
                "session": session,
                "required_confirmation": session_id,
                "agent_copy": native.as_ref().map(|(copy, _)| json!({
                    "items": copy.items(),
                    "blocked": copy.blocked(),
                })),
                "disclosure": native.as_ref().map_or_else(
                    || cutokyo_core::app::DELETION_DISCLOSURE.to_owned(),
                    |(copy, _)| copy.disclosure(),
                ),
            }),
        );
    }
    if confirm_session != Some(session_id) {
        return Err(ContractError::new(
            ErrorCode::InvalidInput,
            "session deletion confirmation must exactly repeat the session ID",
        ));
    }
    drop(queries);
    let owner = LockOwner::current("cli", None)?;
    let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
    let receipt = match &native {
        Some((copy, roots)) => core.delete_session_everywhere(&session.session_id, copy, roots)?,
        None => core.delete_session(&session.session_id)?,
    };
    json_success("sessions.delete", &receipt)
}

fn sessions(
    app: &Application,
    paths: &RuntimePaths,
    command: SessionsCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        SessionsCommand::List(arguments) => session_search(app, paths, *arguments, "sessions.list"),
        SessionsCommand::Search(arguments) => {
            session_search(app, paths, *arguments, "sessions.search")
        }
        SessionsCommand::Show { session_id } => {
            let queries = app.open_read_only(&paths.database_file)?;
            let session = queries
                .session(&session_id)?
                .ok_or_else(|| ContractError::new(ErrorCode::NotFound, "session was not found"))?;
            let usage = queries.usage(&session.session_id)?;
            json_success(
                "sessions.show",
                &json!({"session": session, "usage": usage}),
            )
        }
        SessionsCommand::Export { session_id } => {
            let queries = app.open_read_only(&paths.database_file)?;
            let detail = queries
                .session_detail(&session_id)?
                .ok_or_else(|| ContractError::new(ErrorCode::NotFound, "session was not found"))?;
            let markdown = session_markdown(&detail)?;
            json_success(
                "sessions.export",
                &json!({"session_id": session_id, "markdown": markdown}),
            )
        }
        SessionsCommand::Resume {
            session_id,
            execute,
        } => {
            let queries = app.open_read_only(&paths.database_file)?;
            let plan = queries.resume_plan(&session_id)?;
            let launch = if execute {
                Some(app.launch_terminal_resume(paths, &plan, &cli_path(paths, true)?)?)
            } else {
                None
            };
            json_success(
                "sessions.resume",
                &json!({"executed": launch.as_ref().is_some_and(|receipt| receipt.harness_started), "nativeSessionConfirmed": false, "launch": launch, "plan": plan}),
            )
        }
        SessionsCommand::Delete {
            session_id,
            everywhere,
            confirm_session,
        } => delete_session(
            app,
            paths,
            &session_id,
            everywhere,
            confirm_session.as_deref(),
        ),
        SessionsCommand::DeleteAll { confirm } => {
            if confirm.is_none() {
                let queries = app.open_read_only(&paths.database_file)?;
                return json_success(
                    "sessions.delete_all",
                    &json!({
                        "preview": true,
                        "row_counts": queries.diagnostic_row_counts()?,
                        "required_confirmation": cutokyo_core::app::DELETE_ALL_CONFIRMATION,
                        "disclosure": cutokyo_core::app::DELETION_DISCLOSURE
                    }),
                );
            }
            let owner = LockOwner::current("cli", None)?;
            let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
            let receipt = core.delete_all(confirm.as_deref().unwrap_or_default())?;
            json_success("sessions.delete_all", &receipt)
        }
    }
}

fn session_search(
    app: &Application,
    paths: &RuntimePaths,
    arguments: SearchArgs,
    command: &'static str,
) -> Result<CommandSuccess, ContractError> {
    if arguments.fixture.as_deref() == Some("all") {
        return fixture_session_search(app, arguments, command);
    }
    let queries = app.open_read_only(&paths.database_file)?;
    let paged = arguments.page;
    let (limit, offset) = (arguments.limit, arguments.offset);
    let request = search_request(arguments);
    if paged {
        json_success(command, &queries.search_sessions_page(&request)?)
    } else {
        let mut listed = json_success(command, &queries.search_sessions(&request)?)?;
        listed.note = render::more_sessions(&listed.data, limit, offset);
        Ok(listed)
    }
}

fn fixture_session_search(
    app: &Application,
    arguments: SearchArgs,
    command: &'static str,
) -> Result<CommandSuccess, ContractError> {
    // The system temp directory is OS-selected; macOS places it under the `/var`
    // symlink, which the spool's ancestor checks would otherwise refuse.
    let temporary_root = cutokyo_core::config::resolve_trusted_root(&std::env::temp_dir());
    let directory = tempfile::tempdir_in(temporary_root).map_err(|_| {
        ContractError::new(
            ErrorCode::Internal,
            "could not create the deterministic CLI fixture world",
        )
    })?;
    let spool_path = directory.path().join("spool");
    let database_path = directory.path().join("fixture.sqlite3");
    let capture = app.open_capture(&spool_path)?;
    for (index, harness, label, native_resume_id) in [
        (1_u8, Harness::ClaudeCode, "claude", "claude-native-fixture"),
        (2_u8, Harness::Codex, "codex", "codex-thread-fixture"),
        (
            3_u8,
            Harness::OpenCode,
            "opencode",
            "opencode-native-fixture",
        ),
    ] {
        capture.capture(&fixture_observation(
            index,
            harness,
            label,
            native_resume_id,
        )?)?;
    }
    let owner = LockOwner::current("cli-fixture", None)?;
    let core = app.open_local(&database_path, &spool_path, owner)?;
    core.drain()?;
    let paged = arguments.page;
    let request = search_request(arguments);
    if paged {
        json_success(command, &core.search_sessions_page(&request)?)
    } else {
        json_success(command, &core.search_sessions(&request)?)
    }
}

fn fixture_observation(
    index: u8,
    harness: Harness,
    label: &str,
    native_resume_id: &str,
) -> Result<RawObservation, ContractError> {
    let observed_at = Timestamp::parse(format!("2026-09-19T12:00:0{index}Z"))?;
    let session_id = format!("session:fixture:{label}");
    let observation_id = format!("obs:fixture:{label}");
    Ok(RawObservation {
        observation_id: ObservationId::parse(observation_id.clone())?,
        harness,
        observed_at: observed_at.clone(),
        kind: "fixture_message".to_owned(),
        source: SourceProvenance {
            channel: CaptureChannel::HookOrPlugin,
            captured_at: observed_at,
            native: NativeIdentity {
                event_id: Some(format!("event:fixture:{label}")),
                resume_id: Some(native_resume_id.to_owned()),
                session_key: session_id.clone(),
                sequence: Some(u64::from(index)),
            },
            parser_version: "cli-fixture-v1".to_owned(),
            confidence: Confidence::Observed,
            coverage: Coverage {
                state: CoverageState::Complete,
                scope: "deterministic synthetic CLI acceptance fixture".to_owned(),
                gaps: Vec::new(),
            },
        },
        payload: json!({
            "session_id": session_id,
            "project_id": "project:fixture",
            "project": "cutokyo-fixture",
            "project_path": "/synthetic/cutokyo-fixture",
            "branch": format!("fixture/{label}"),
            "title": format!("{label} synthetic session"),
            "message_id": format!("message:fixture:{label}"),
            "text": format!("deterministic searchable {label} transcript"),
            "tool_name": "Read",
            "skill_name": "cutokyo-contract",
            "agent_name": "fixture-agent"
        }),
    })
}

fn retention(
    app: &Application,
    paths: &RuntimePaths,
    command: RetentionCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        RetentionCommand::Preview { days, write_plan } => {
            let queries = app.open_read_only(&paths.database_file)?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| {
                ContractError::new(ErrorCode::Internal, "system clock is before Unix epoch")
            })?;
            let seconds = i64::try_from(now.as_secs()).map_err(|_| {
                ContractError::new(
                    ErrorCode::Internal,
                    "system clock is outside supported range",
                )
            })?;
            let plan =
                queries.preview_retention(days, &Timestamp::from_unix_timestamp(seconds)?)?;
            if let Some(path) = write_plan {
                write_private_json(&path, &plan)?;
            }
            json_success("retention.preview", &plan)
        }
        RetentionCommand::Apply {
            plan,
            confirm_digest,
        } => {
            let bytes =
                read_bounded_regular_file(&plan, RETENTION_PLAN_MAX_BYTES, "retention plan")?;
            let plan: cutokyo_core::app::RetentionPlan =
                serde_json::from_slice(&bytes).map_err(|_| {
                    ContractError::new(ErrorCode::InvalidContract, "retention plan JSON is invalid")
                })?;
            if plan.plan_digest != confirm_digest {
                return Err(ContractError::new(
                    ErrorCode::InvalidInput,
                    "retention confirmation digest does not match the preview",
                ));
            }
            let owner = LockOwner::current("cli", None)?;
            let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
            let receipt = core.apply_retention(&plan)?;
            json_success(
                "retention.apply",
                &json!({"plan_digest": plan.plan_digest, "deleted": receipt}),
            )
        }
    }
}

fn config(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    command: ConfigCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        ConfigCommand::Get { key, show_origin } => {
            app.validate_public_setting_key(&key)?;
            let resolved = app.resolve_settings(paths, overrides)?;
            let effective = resolved.effective.get(&key).ok_or_else(|| {
                ContractError::new(
                    ErrorCode::Internal,
                    "effective configuration key is missing",
                )
            })?;
            if show_origin {
                json_success("config.get", effective)
            } else {
                json_success("config.get", &effective.value)
            }
        }
        ConfigCommand::Set { key, value } => {
            app.validate_public_setting_key(&key)?;
            let patch = setting_patch(&key, &value)?;
            let persisted = app.write_settings_patch(paths, &patch)?;
            let effective = app.resolve_settings(paths, overrides)?;
            json_success(
                "config.set",
                &json!({
                    "persisted": persisted,
                    "effective": effective.effective.get(&key),
                    "note": "environment or CLI overrides may remain effective without changing the user file"
                }),
            )
        }
        ConfigCommand::List { show_origin } => {
            let resolved = app.resolve_settings(paths, overrides)?;
            if show_origin {
                json_success("config.list", &resolved.effective)
            } else {
                json_success("config.list", &resolved.settings)
            }
        }
    }
}

fn native_hook(
    app: &Application,
    paths: &RuntimePaths,
    harness: &str,
    version: &str,
) -> CommandSuccess {
    let result = (|| {
        let harness =
            serde_json::from_value::<cutokyo_domain::Harness>(json!(harness)).map_err(|_| {
                ContractError::new(ErrorCode::InvalidInput, "invalid native capture harness")
            })?;
        let bytes = read_bounded_stdin(STDIN_MAX_BYTES)?;
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| ContractError::new(ErrorCode::Internal, "capture clock is unavailable"))?;
        // Millisecond precision keeps hooks that fire within one second in order.
        let timestamp =
            Timestamp::from_unix_timestamp_millis(i64::try_from(timestamp.as_millis()).map_err(
                |_| ContractError::new(ErrorCode::Internal, "capture clock exceeds bounds"),
            )?)?;
        app.capture_native_hook(paths, harness, version, &bytes, timestamp)
    })();
    if let Err(error) = result {
        errln!(
            "Cutokyo native capture unavailable: {}. The harness may continue.",
            error.message
        );
    }
    // agy reads every hook's stdout as a JSON decision; an empty object changes nothing.
    if harness == "antigravity" {
        outln!("{{}}");
    }
    let mut receipt = success("native-hook", Value::Null);
    receipt.render = false;
    receipt
}

fn resume_terminal(app: &Application, request: &Path) -> Result<CommandSuccess, ContractError> {
    app.run_terminal_resume_helper(request)?;
    let mut receipt = success("resume-terminal", Value::Null);
    receipt.render = false;
    Ok(receipt)
}

fn parse_harness(name: &str) -> Result<Harness, ContractError> {
    match name {
        "claude_code" => Ok(Harness::ClaudeCode),
        "codex" => Ok(Harness::Codex),
        "opencode" => Ok(Harness::OpenCode),
        "antigravity" => Ok(Harness::Antigravity),
        _ => Err(ContractError::new(
            ErrorCode::InvalidInput,
            "harness must be claude_code, codex, opencode, or antigravity",
        )),
    }
}

fn history(
    app: &Application,
    paths: &RuntimePaths,
    command: HistoryCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        HistoryCommand::Status => {
            let queries = app.open_read_only(&paths.database_file)?;
            json_success("history", &queries.history_import_status()?)
        }
        HistoryCommand::Import {
            harness,
            restore_deleted,
            max_seconds,
        } => {
            let harnesses = harness
                .iter()
                .map(|name| parse_harness(name))
                .collect::<Result<Vec<_>, _>>()?;
            let owner = LockOwner::current("cli", None)?;
            let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
            let span = info_span!("ingest", operation = "history_import");
            let _entered = span.enter();
            let mut options = HistoryImportOptions::unbounded(harnesses);
            options.restore_deleted = restore_deleted;
            options.max_duration = max_seconds.map(std::time::Duration::from_secs);
            let report = core.import_native_history(&HistoryRoots::discover()?, &options)?;
            info!(
                bytes_read = report.bytes_read,
                complete = report.complete,
                status = "complete",
                "history import completed"
            );
            json_success("history", &report)
        }
    }
}

fn drain(app: &Application, paths: &RuntimePaths) -> Result<CommandSuccess, ContractError> {
    let owner = LockOwner::current("cli", None)?;
    let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
    let span = info_span!("ingest", operation = "drain");
    let _entered = span.enter();
    let report = core.drain()?;
    info!(
        attempted = report.attempted,
        inserted = report.inserted,
        duplicates = report.duplicates,
        quarantined = report.quarantined,
        status = "complete",
        "ingest drain completed"
    );
    json_success("drain", &report)
}

fn capture_setup(
    app: &Application,
    paths: &RuntimePaths,
    harness: &str,
    dry_run: bool,
    recover: bool,
    uninstall: bool,
) -> Result<CommandSuccess, ContractError> {
    let harness = serde_json::from_value::<cutokyo_domain::Harness>(json!(harness))
        .map_err(|_| ContractError::new(ErrorCode::InvalidInput, "invalid harness"))?;
    let operation = if recover {
        cutokyo_core::app::CaptureSetupOperation::Recover
    } else if uninstall {
        cutokyo_core::app::CaptureSetupOperation::Uninstall
    } else {
        cutokyo_core::app::CaptureSetupOperation::Install
    };
    let install = !dry_run && operation != cutokyo_core::app::CaptureSetupOperation::Uninstall;
    let plan = app.preview_capture_setup(
        capture_spec(app, paths, harness, operation, install)?,
        operation,
    )?;
    if dry_run {
        json_success("capture-setup", &plan.preview)
    } else {
        json_success("capture-setup", &app.execute_capture_setup(&plan)?)
    }
}

fn capture_spec(
    app: &Application,
    paths: &RuntimePaths,
    harness: cutokyo_domain::Harness,
    operation: cutokyo_core::app::CaptureSetupOperation,
    install: bool,
) -> Result<cutokyo_core::app::CaptureSetupSpec, ContractError> {
    let receiver = cli_path(paths, install)?;
    let (native_executable, version) = app.capture_harness(harness, operation, &receiver)?;
    Ok(cutokyo_core::app::CaptureSetupSpec {
        roots: inventory_roots()?,
        paths: paths.clone(),
        receiver,
        native_executable,
        version,
        harness,
    })
}

fn inventory_roots() -> Result<cutokyo_core::app::InventoryRoots, ContractError> {
    cutokyo_core::app::InventoryRoots::discover(Vec::new())
        .map_err(|message| ContractError::new(ErrorCode::CapabilityUnavailable, message))
}

/// The command agents run, the same path the desktop app registers. Only an
/// operation that writes agent configuration (`install`) refreshes the copy;
/// previews and removals read the existing copy, or this executable before any
/// copy exists, when no agent can be running the stable path yet.
fn cli_path(paths: &RuntimePaths, install: bool) -> Result<PathBuf, ContractError> {
    let executable = std::env::current_exe().map_err(|_| {
        ContractError::new(
            ErrorCode::CapabilityUnavailable,
            "Cutokyo CLI path is unavailable",
        )
    })?;
    if !install {
        let stable = cutokyo_core::executables::stable_cli_path(&executable, &paths.data_dir);
        return Ok(if stable.is_file() { stable } else { executable });
    }
    cutokyo_core::executables::stable_cli(&executable, &paths.data_dir).map_err(|error| {
        ContractError::new(
            ErrorCode::CapabilityUnavailable,
            format!("Could not copy the Cutokyo CLI into its data directory: {error}"),
        )
    })
}

/// Registers Cutokyo search in every detected agent when enabled and removes
/// Cutokyo's entry when disabled, as the desktop toggle does.
fn reconcile_search_mcp(
    app: &Application,
    paths: &RuntimePaths,
    enabled: bool,
) -> Result<Vec<String>, ContractError> {
    let command = [
        cli_path(paths, enabled)?.into_os_string(),
        "--data-dir".into(),
        paths.data_dir.clone().into_os_string(),
        "--config-file".into(),
        paths.config_file.clone().into_os_string(),
        "mcp".into(),
        "serve".into(),
    ]
    .map(|part| part.to_string_lossy().into_owned());
    let notices = app.reconcile_search_mcp(
        &inventory_roots()?,
        &paths.data_dir.join("inventory-recovery"),
        &command,
        enabled,
    );
    if enabled && notices.is_empty() {
        app.record_search_registration(paths, true)?;
    }
    Ok(notices)
}

fn setup(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    dry_run: bool,
) -> Result<CommandSuccess, ContractError> {
    let would_change = search_registration_due(app, paths, overrides, true);
    let mut plan = app.setup(paths, dry_run)?;
    // `main` does this once the command has succeeded.
    plan.actions.push(cutokyo_core::app::SetupAction {
        action: "register_search_server".to_owned(),
        target: "detected_agents".to_owned(),
        would_change,
    });
    json_success("setup", &plan)
}

/// Removes everything Cutokyo installed into the agents before its own setup
/// state, so no hook, plugin or MCP entry is left calling a removed executable.
fn uninstall(app: &Application, paths: &RuntimePaths) -> Result<CommandSuccess, ContractError> {
    use cutokyo_domain::Harness;
    let mut capture = serde_json::Map::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let key = harness.as_str();
        let operation = cutokyo_core::app::CaptureSetupOperation::Uninstall;
        let spec = capture_spec(app, paths, harness, operation, false)?;
        let plan = app.preview_capture_setup(spec, operation)?;
        let outcome = if app.execute_capture_setup(&plan)?.changed {
            json!("removed")
        } else {
            json!("not_installed")
        };
        capture.insert(key.to_owned(), outcome);
    }
    let search_mcp_notices = reconcile_search_mcp(app, paths, false)?;
    app.record_search_registration(paths, false)?;
    let receipt = app.uninstall(paths)?;
    json_success(
        "uninstall",
        &json!({
            "capture": capture,
            "search_mcp_notices": search_mcp_notices,
            "managed_state_found": receipt.managed_state_found,
            "removed": receipt.removed,
            "history_preserved": receipt.history_preserved,
        }),
    )
}

fn hook(app: &Application, paths: &RuntimePaths) -> Result<CommandSuccess, ContractError> {
    let bytes = read_bounded_stdin(STDIN_MAX_BYTES)?;
    let observation: RawObservation = serde_json::from_slice(&bytes).map_err(|error| {
        ContractError::new(
            ErrorCode::InvalidContract,
            "hook observation JSON is invalid",
        )
        .at_field(
            "stdin",
            "one raw-observation JSON object",
            format!(
                "malformed JSON at line {}, column {}",
                error.line(),
                error.column()
            ),
        )
    })?;
    let capture = app.open_capture(&paths.spool_dir)?;
    let span = info_span!("ingest", operation = "hook_spool");
    let _entered = span.enter();
    let receipt = capture.capture(&observation)?;
    Ok(success(
        "hook",
        json!({
            "observation_id": receipt.observation_id.as_str(),
            "entry_key": receipt.entry_key
        }),
    ))
}

fn spool(
    app: &Application,
    paths: &RuntimePaths,
    command: SpoolCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        SpoolCommand::Status => {
            let capture = app.open_capture(&paths.spool_dir)?;
            json_success("spool.status", &capture.status()?)
        }
        SpoolCommand::Acknowledge { entry_key } => {
            let owner = LockOwner::current("cli", None)?;
            let core = app.open_local(&paths.database_file, &paths.spool_dir, owner)?;
            core.acknowledge_quarantine(&entry_key)?;
            Ok(success(
                "spool.acknowledge",
                json!({"entry_key": entry_key, "acknowledged": true}),
            ))
        }
    }
}

fn plugin(
    _app: &Application,
    paths: &RuntimePaths,
    command: PluginCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        PluginCommand::Verify { path } => {
            let verifier =
                cutokyo_core::plugin::PluginVerifier::new().map_err(plugin_contract_error)?;
            let report = verifier.verify_path(&path).map_err(plugin_contract_error)?;
            json_success(
                "plugin.verify",
                &json!({
                    "valid": true,
                    "runtime_validation": true,
                    "report": report
                }),
            )
        }
        PluginCommand::List => {
            let mut manifests = Vec::new();
            if let Ok(entries) = fs::read_dir(&paths.plugin_dir) {
                for entry in entries.filter_map(Result::ok) {
                    if entry.path().extension().and_then(|value| value.to_str()) == Some("json") {
                        manifests.push(entry.file_name().to_string_lossy().into_owned());
                    }
                }
            }
            manifests.sort();
            json_success("plugin.list", &manifests)
        }
    }
}

fn mcp(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    command: &McpCommand,
) -> Result<CommandSuccess, ContractError> {
    match command {
        McpCommand::Manifest => json_success("mcp.manifest", &mcp_manifest()),
        McpCommand::List => {
            let resolved = app.resolve_settings(paths, overrides)?;
            json_success(
                "mcp.list",
                &json!({
                    "cutokyo_read_only": {
                        "enabled": resolved.settings.search_mcp_enabled,
                        "tools": mcp_manifest()["tools"]
                    },
                    "central_broker": {"upstreams": [], "failures_are_contained": true}
                }),
            )
        }
        McpCommand::Enable | McpCommand::Disable => {
            let enabled = matches!(command, &McpCommand::Enable);
            app.write_settings_patch(
                paths,
                &SettingsPatch {
                    search_mcp_enabled: Some(enabled),
                    ..SettingsPatch::default()
                },
            )?;
            let notices = reconcile_search_mcp(app, paths, enabled)?;
            json_success(
                if enabled { "mcp.enable" } else { "mcp.disable" },
                &json!({"enabled": enabled, "notices": notices}),
            )
        }
        McpCommand::Serve { once } => serve_mcp(app, paths, overrides, *once),
    }
}

fn serve_mcp(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    once: bool,
) -> Result<CommandSuccess, ContractError> {
    let resolved = app.resolve_settings(paths, overrides)?;
    if !resolved.settings.search_mcp_enabled {
        return Err(ContractError::new(
            ErrorCode::CapabilityUnavailable,
            "the read-only Cutokyo MCP is disabled",
        ));
    }
    if once {
        serve_mcp_probe_once()?;
    } else {
        if matches!(paths.database_file.try_exists(), Ok(false)) {
            // An agent may add this server before Cutokyo ever ran. Start its history here;
            // the refresher reads what does not fit in this first pass.
            app.refresh_history(paths, &HistoryRoots::discover()?, HISTORY_REFRESH_SLICE)?;
        }
        let queries = app.open_read_only(&paths.database_file)?;
        spawn_history_refresher(*app, paths.clone());
        cutokyo_core::mcp::serve_stdio(Arc::new(queries))?;
    }
    Ok(CommandSuccess {
        command: "mcp.serve",
        data: json!({"handled": u8::from(once)}),
        exit: 0,
        render: false,
        note: None,
    })
}

/// How often a running search MCP re-reads native history and drains hook events.
const HISTORY_REFRESH_INTERVAL: Duration = Duration::from_mins(5);
/// Longest the refresher holds the writer lock in one pass.
const HISTORY_REFRESH_SLICE: Duration = Duration::from_secs(5);
/// Gap between passes of a large backlog, so a desktop can claim the writer lock.
const HISTORY_REFRESH_PAUSE: Duration = Duration::from_secs(1);

/// Keeps local history current while the read-only MCP runs. Without this, history
/// only advanced while a desktop window was open, and every agent query silently
/// read a stale store. The MCP itself never writes: each pass briefly takes the
/// writer lock as an ordinary CLI core and yields it to any other owner.
fn spawn_history_refresher(app: Application, paths: RuntimePaths) {
    std::thread::spawn(move || {
        loop {
            refresh_history_until_current(app, &paths);
            std::thread::sleep(HISTORY_REFRESH_INTERVAL);
        }
    });
}

fn refresh_history_until_current(app: Application, paths: &RuntimePaths) {
    let roots = match HistoryRoots::discover() {
        Ok(roots) => roots,
        Err(error) => {
            warn!(code = ?error.code, "history refresh could not locate harness history");
            return;
        }
    };
    let mut inserted_total = 0_u64;
    loop {
        match app.refresh_history(paths, &roots, HISTORY_REFRESH_SLICE) {
            Ok(HistoryRefresh::Ran { complete, inserted }) => {
                inserted_total = inserted_total.saturating_add(inserted);
                if complete {
                    info!(
                        inserted = inserted_total,
                        status = "complete",
                        "history refresh completed"
                    );
                    return;
                }
                std::thread::sleep(HISTORY_REFRESH_PAUSE);
            }
            Ok(HistoryRefresh::WriterBusy) => return,
            Err(error) => {
                warn!(code = ?error.code, "history refresh failed");
                return;
            }
        }
    }
}

fn serve_mcp_probe_once() -> Result<(), ContractError> {
    let mut line = String::new();
    let read = io::stdin()
        .read_line(&mut line)
        .map_err(|_| ContractError::new(ErrorCode::Internal, "failed to read MCP request"))?;
    if read == 0 {
        return Ok(());
    }
    if line.len() > 1024 * 1024 {
        return Err(ContractError::new(
            ErrorCode::InvalidContract,
            "MCP request exceeds the one-megabyte line bound",
        ));
    }
    let request: Value = serde_json::from_str(&line).map_err(|_| {
        ContractError::new(ErrorCode::InvalidContract, "MCP request is malformed JSON")
    })?;
    let response = mcp_probe_response(&request);
    outln!(
        "{}",
        serde_json::to_string(&response).map_err(|error| json_error(&error))?
    );
    io::stdout()
        .flush()
        .map_err(|_| ContractError::new(ErrorCode::Internal, "failed to flush MCP response"))
}

fn mcp_probe_response(request: &Value) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cutokyo-read-only", "version": env!("CARGO_PKG_VERSION")}
        })),
        "tools/list" => Ok(json!({"tools": mcp_manifest()["tools"]})),
        _ => Err(ContractError::new(
            ErrorCode::InvalidInput,
            "the finite MCP probe accepts only initialize or tools/list; use regular serve for tool calls",
        )),
    };
    match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": error.message, "data": {"cutokyo_code": error.code}}
        }),
    }
}

fn bundle_command(
    app: &Application,
    paths: &RuntimePaths,
    overrides: &SettingsOverrides,
    arguments: BundleArgs,
) -> Result<CommandSuccess, ContractError> {
    let manifest = bundle::preview(paths, arguments.include_crash);
    let Some(output) = arguments.output else {
        return json_success("bundle", &manifest);
    };
    let config = app.resolve_settings(paths, overrides)?;
    let doctor = app.doctor(paths, overrides);
    let receipt = bundle::create(
        paths,
        &output,
        arguments.include_crash,
        &app.contract_snapshot(),
        &config,
        &doctor,
    )
    .map_err(|message| ContractError::new(ErrorCode::Internal, message))?;
    if arguments.clear_crash {
        replace_crash_before_clear_for_internal_test(paths)
            .map_err(|message| ContractError::new(ErrorCode::Internal, message))?;
        receipt.clear_included_crash(paths).map_err(|message| {
            ContractError::new(
                ErrorCode::Internal,
                format!("bundle succeeded but the crash record could not be cleared: {message}"),
            )
        })?;
    }
    json_success("bundle", &receipt)
}

fn search_request(arguments: SearchArgs) -> SessionSearch {
    SessionSearch {
        text: arguments
            .query
            .or_else(|| (!arguments.words.is_empty()).then(|| arguments.words.join(" "))),
        project: arguments.project,
        branch: arguments.branch,
        harness: arguments.harness,
        opened_in: arguments.opened_in,
        from: arguments.from,
        until: arguments.until,
        tool: arguments.tool,
        skill: arguments.skill,
        agent: arguments.agent,
        limit: arguments.limit,
        offset: arguments.offset,
        mode: if arguments.phrase {
            cutokyo_core::app::SearchMode::Phrase
        } else {
            cutokyo_core::app::SearchMode::Terms
        },
        sort: if arguments.sort == "newest" {
            cutokyo_core::app::SearchSort::Newest
        } else {
            cutokyo_core::app::SearchSort::Relevance
        },
    }
}

fn parse_overrides(cli: &Cli) -> Result<SettingsOverrides, ContractError> {
    let retention_days = cli
        .retention_days
        .as_deref()
        .map(parse_retention_value)
        .transpose()?
        .map(|value| value.map_or(RetentionOverride::KeepUntilDeleted, RetentionOverride::Days));
    Ok(SettingsOverrides {
        proxy_enabled: cli.proxy_enabled,
        search_mcp_enabled: cli.search_mcp_enabled,
        retention_days,
        claude_mcp_config: cli.claude_mcp_config.clone(),
    })
}

fn setting_patch(key: &str, value: &str) -> Result<SettingsPatch, ContractError> {
    let mut patch = SettingsPatch::default();
    match key {
        "proxy_enabled" => patch.proxy_enabled = Some(parse_bool(value)?),
        "search_mcp_enabled" => patch.search_mcp_enabled = Some(parse_bool(value)?),
        "claude_mcp_config" => patch.claude_mcp_config = Some(value.to_owned()),
        "retention_days" => {
            patch.retention_days = parse_retention_value(value)?
                .map_or(RetentionPatch::KeepUntilDeleted, RetentionPatch::Days);
        }
        _ => {
            return Err(ContractError::new(
                ErrorCode::InvalidInput,
                "unknown configuration key",
            ));
        }
    }
    patch.validate()?;
    Ok(patch)
}

fn parse_retention_value(value: &str) -> Result<Option<u32>, ContractError> {
    if matches!(value, "keep" | "none" | "null") {
        return Ok(None);
    }
    let days = value.parse::<u32>().map_err(|_| {
        ContractError::new(
            ErrorCode::InvalidInput,
            "retention must be keep or a number of days",
        )
    })?;
    SettingsPatch {
        retention_days: RetentionPatch::Days(days),
        ..SettingsPatch::default()
    }
    .validate()?;
    Ok(Some(days))
}

fn parse_bool(value: &str) -> Result<bool, ContractError> {
    match value {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(ContractError::new(
            ErrorCode::InvalidInput,
            "boolean setting must be true, false, 1, or 0",
        )),
    }
}

fn plugin_contract_error(error: cutokyo_core::plugin::PluginVerificationError) -> ContractError {
    use cutokyo_core::plugin::PluginDiagnosticCode;

    let diagnostic = *error.diagnostic;
    let code = match diagnostic.code {
        PluginDiagnosticCode::UnsupportedMajor => ErrorCode::UnsupportedProtocolMajor,
        PluginDiagnosticCode::BoundExceeded => ErrorCode::CapacityReached,
        _ => ErrorCode::InvalidContract,
    };
    let mut context = Vec::new();
    if let Some(direction) = diagnostic.direction {
        context.push(format!("direction={direction:?}"));
    }
    if let Some(index) = diagnostic.message_index {
        context.push(format!("message_index={index}"));
    }
    if let Some(request_id) = diagnostic.request_id {
        context.push(format!("request_id={request_id}"));
    }
    let message = if context.is_empty() {
        diagnostic.message
    } else {
        format!("{} ({})", diagnostic.message, context.join(", "))
    };
    ContractError::new(code, message).at_field(
        diagnostic.field,
        diagnostic.expected,
        diagnostic.actual,
    )
}

fn mcp_manifest() -> Value {
    let surface = cutokyo_core::mcp::surface_manifest();
    let tools = surface
        .own_tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.operation,
                "inputSchema": {
                    "$schema": "https://json-schema.org/draft/2020-12/schema",
                    "type": "object"
                },
                "readOnlyHint": tool.read_only,
                "destructiveHint": tool.destructive,
                "idempotentHint": tool.idempotent,
                "boundary": tool.boundary
            })
        })
        .collect::<Vec<_>>();
    json!({
        "tools": tools,
        "mutation_tools": [],
        "automatic_context_injection": false,
        "surface": surface
    })
}

fn read_bounded_regular_file(
    path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<Vec<u8>, ContractError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| {
        ContractError::new(
            ErrorCode::InvalidInput,
            format!("{label} could not be inspected"),
        )
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(ContractError::new(
            ErrorCode::InvalidInput,
            format!("{label} must be a regular non-symlink file"),
        ));
    }
    if metadata.len() > max_bytes {
        return Err(ContractError::new(
            ErrorCode::InvalidContract,
            format!("{label} exceeds its bounded size"),
        ));
    }
    fs::read(path).map_err(|_| {
        ContractError::new(
            ErrorCode::InvalidInput,
            format!("{label} could not be read"),
        )
    })
}

fn read_bounded_stdin(max: u64) -> Result<Vec<u8>, ContractError> {
    let mut bytes = Vec::new();
    io::stdin()
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| ContractError::new(ErrorCode::Internal, "failed to read stdin"))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max {
        return Err(ContractError::new(
            ErrorCode::InvalidContract,
            "stdin exceeds the eight-megabyte observation bound",
        ));
    }
    Ok(bytes)
}

fn write_private_json<T: Serialize>(path: &Path, value: &T) -> Result<(), ContractError> {
    let parent = path
        .parent()
        .ok_or_else(|| ContractError::new(ErrorCode::InvalidInput, "output path has no parent"))?;
    fs::create_dir_all(parent).map_err(|_| {
        ContractError::new(ErrorCode::Internal, "failed to create output directory")
    })?;
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| json_error(&error))?;
    bytes.push(b'\n');
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|_| {
        ContractError::new(
            ErrorCode::Internal,
            "failed to create output temporary file",
        )
    })?;
    temporary
        .write_all(&bytes)
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|_| {
            ContractError::new(ErrorCode::Internal, "failed to flush output temporary file")
        })?;
    set_private_file(temporary.path())?;
    temporary.persist(path).map_err(|_| {
        ContractError::new(
            ErrorCode::Internal,
            "failed to atomically publish output file",
        )
    })?;
    Ok(())
}

#[cfg(unix)]
fn set_private_file(path: &Path) -> Result<(), ContractError> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|_| {
        ContractError::new(
            ErrorCode::Internal,
            "failed to set owner-only output permissions",
        )
    })
}

#[cfg(not(unix))]
fn set_private_file(_path: &Path) -> Result<(), ContractError> {
    Ok(())
}

fn json_success<T: Serialize>(
    command: &'static str,
    value: &T,
) -> Result<CommandSuccess, ContractError> {
    Ok(success(command, to_value(value)?))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, ContractError> {
    serde_json::to_value(value).map_err(|error| json_error(&error))
}

fn json_error(error: &serde_json::Error) -> ContractError {
    ContractError::new(
        ErrorCode::Internal,
        format!("failed to serialize safe structured output: {error}"),
    )
}

fn success(command: &'static str, data: Value) -> CommandSuccess {
    CommandSuccess {
        command,
        data,
        exit: 0,
        render: true,
        note: None,
    }
}

fn render_success(success: &CommandSuccess, json_output: bool, pending_crash: bool) -> ExitCode {
    if json_output {
        let envelope = JsonSuccess {
            schema_version: JSON_SCHEMA_VERSION,
            command: success.command,
            ok: success.exit == 0,
            data: &success.data,
            meta: JsonMeta {
                app_version: env!("CARGO_PKG_VERSION"),
                pending_crash_record: pending_crash,
            },
        };
        match serde_json::to_string(&envelope) {
            Ok(encoded) => outln!("{encoded}"),
            Err(error_value) => {
                errln!("failed to serialize JSON response: {error_value}");
                return ExitCode::from(70);
            }
        }
    } else {
        render_human(success);
    }
    ExitCode::from(success.exit)
}

fn render_human(success: &CommandSuccess) {
    if success.command == "version" {
        let version = success
            .data
            .get("app_version")
            .and_then(Value::as_str)
            .unwrap_or(env!("CARGO_PKG_VERSION"));
        outln!("cutokyo {version}");
        return;
    }
    if success.command == "doctor" {
        outln!("Cutokyo doctor");
        outln!("  process liveness: alive");
        outln!(
            "  product readiness: {}",
            if success.exit == 0 {
                "ready"
            } else {
                "not ready"
            }
        );
        if let Some(checks) = success.data.get("checks").and_then(Value::as_array) {
            for check in checks {
                let status = check
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let id = check.get("id").and_then(Value::as_str).unwrap_or("check");
                let message = check
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                outln!("  [{status:4}] {id}: {message}");
            }
        }
        return;
    }
    if success.command == "sync" {
        sync::render(&success.data);
        return;
    }
    out!("{}", render::text(success.command, &success.data));
    if let Some(note) = &success.note {
        out!("{note}");
    }
}

fn render_failure(
    command: &str,
    error_value: &ContractError,
    json_output: bool,
    pending_crash: bool,
) -> ExitCode {
    if json_output {
        let envelope = JsonFailure {
            schema_version: JSON_SCHEMA_VERSION,
            command,
            ok: false,
            error: error_value,
            meta: JsonMeta {
                app_version: env!("CARGO_PKG_VERSION"),
                pending_crash_record: pending_crash,
            },
        };
        match serde_json::to_string(&envelope) {
            Ok(encoded) => outln!("{encoded}"),
            Err(serialization_error) => {
                errln!("failed to serialize JSON error: {serialization_error}");
            }
        }
    } else {
        errln!("cutokyo: {}", error_value.message);
        if let Some(field) = &error_value.field {
            errln!("  field: {field}");
        }
        if let Some(expected) = &error_value.expected {
            errln!("  expected: {expected}");
        }
        if let Some(actual) = &error_value.actual {
            errln!("  actual: {actual}");
        }
    }
    ExitCode::from(exit_code(error_value.code))
}

const fn exit_code(code: ErrorCode) -> u8 {
    match code {
        ErrorCode::InvalidInput => 64,
        ErrorCode::InvalidContract | ErrorCode::UnsupportedProtocolMajor => 65,
        ErrorCode::CapabilityUnavailable
        | ErrorCode::WriterAlreadyOwned
        | ErrorCode::NotFound
        | ErrorCode::Cancelled => 69,
        ErrorCode::Unhealthy | ErrorCode::CapacityReached => 78,
        // Internal failures and future non-exhaustive codes use software-error exit 70.
        _ => 70,
    }
}

fn command_name(command: Option<&CliCommand>) -> &'static str {
    match command {
        None => "help",
        Some(CliCommand::Setup { .. }) => "setup",
        Some(CliCommand::Uninstall) => "uninstall",
        Some(CliCommand::Sessions { .. }) => "sessions",
        Some(CliCommand::History { .. }) => "history",
        Some(CliCommand::Inventory { .. }) => "inventory",
        Some(CliCommand::Sync(_)) => "sync",
        Some(CliCommand::Retention { .. }) => "retention",
        Some(CliCommand::Config { .. }) => "config",
        Some(CliCommand::CaptureSetup { .. }) => "capture-setup",
        Some(CliCommand::NativeHook { .. }) => "native-hook",
        Some(CliCommand::ResumeTerminal { .. }) => "resume-terminal",
        Some(CliCommand::Hook) => "hook",
        Some(CliCommand::Spool { .. }) => "spool",
        Some(CliCommand::Drain) => "drain",
        Some(CliCommand::Plugin { .. }) => "plugin",
        Some(CliCommand::Mcp { .. }) => "mcp",
        Some(CliCommand::Doctor) => "doctor",
        Some(CliCommand::Bundle(_)) => "bundle",
        Some(CliCommand::Backup { .. }) => "backup",
        Some(CliCommand::Restore { .. }) => "restore",
        Some(CliCommand::Encryption { .. }) => "encryption",
        Some(CliCommand::Contract) => "contract",
        Some(CliCommand::Version) => "version",
    }
}

#[cfg(test)]
mod tests {
    use super::{Cli, ErrorCode, Timestamp, exit_code, setting_patch};
    use clap::{CommandFactory as _, Parser as _};
    use cutokyo_core::{
        bundle::{BundleDiagnostic, build_diagnostic_bundle},
        redaction::REDACTION_MARKER,
    };

    #[test]
    fn cli_rejects_removed_guard_flag_and_setting() {
        assert!(
            Cli::try_parse_from(["cutokyo", "--outgoing-guard-enabled", "true", "version"])
                .is_err()
        );
        assert!(setting_patch("outgoing_guard_enabled", "true").is_err());
        assert!(Cli::try_parse_from(["cutokyo", "guards"]).is_err());
    }

    #[test]
    fn session_list_and_search_options_are_described() -> Result<(), Box<dyn std::error::Error>> {
        let mut cli = Cli::command();
        let sessions = cli
            .find_subcommand_mut("sessions")
            .ok_or("sessions command")?;
        for name in ["list", "search"] {
            let command = sessions.find_subcommand(name).ok_or(name)?;
            for argument in command.get_arguments().filter(|item| !item.is_hide_set()) {
                let id = argument.get_id().as_str();
                let help = argument
                    .get_help()
                    .ok_or_else(|| format!("{name} --{id} has no help"))?
                    .to_string();
                if matches!(id, "from" | "until") {
                    let example = help.rsplit(' ').next().ok_or("example")?;
                    Timestamp::parse(example)?;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn shell_accepts_json_before_or_after_subcommands() {
        assert!(Cli::try_parse_from(["cutokyo", "--json", "version"]).is_ok());
        assert!(Cli::try_parse_from(["cutokyo", "version", "--json"]).is_ok());
        assert!(Cli::try_parse_from(["cutokyo", "sessions", "search", "--json"]).is_ok());
    }

    #[test]
    fn sync_previews_by_default_and_names_its_source_harness() {
        assert!(Cli::try_parse_from(["cutokyo", "sync"]).is_ok());
        assert!(
            Cli::try_parse_from(["cutokyo", "sync", "--from", "codex", "--apply", "--json"])
                .is_ok()
        );
        assert!(Cli::try_parse_from(["cutokyo", "sync", "--from", "cursor"]).is_err());
        assert!(
            Cli::try_parse_from([
                "cutokyo",
                "sync",
                "--from",
                "claude_code",
                "--to",
                "codex,antigravity",
                "--only",
                "skill",
            ])
            .is_ok()
        );
        assert!(Cli::try_parse_from(["cutokyo", "sync", "--to", "codex"]).is_err());
        assert!(Cli::try_parse_from(["cutokyo", "sync", "--project"]).is_err());
    }

    #[test]
    fn shell_rejects_unknown_commands_and_missing_required_values() {
        assert!(Cli::try_parse_from(["cutokyo", "unknown"]).is_err());
        assert!(Cli::try_parse_from(["cutokyo", "config", "set", "proxy_enabled"]).is_err());
        assert!(Cli::try_parse_from(["cutokyo", "retention", "apply"]).is_err());
    }

    #[test]
    fn exit_codes_keep_contract_classes_distinct() {
        assert_eq!(exit_code(ErrorCode::InvalidInput), 64);
        assert_eq!(exit_code(ErrorCode::CapabilityUnavailable), 69);
        assert_eq!(exit_code(ErrorCode::InvalidContract), 65);
        assert_eq!(exit_code(ErrorCode::Unhealthy), 78);
        assert_eq!(exit_code(ErrorCode::Internal), 70);
    }

    #[test]
    fn extension_bundle_projection_has_no_content_or_secret()
    -> Result<(), Box<dyn std::error::Error>> {
        let secret = ["ghp_R7mK2pQ9x", "B4nL6vT8wY1sH3jD5gF0c3c2qPK"].concat();
        let bundle = build_diagnostic_bundle(&[BundleDiagnostic {
            component: "guard".to_owned(),
            category: secret.clone(),
            count: 1,
        }])?;
        let serialized = serde_json::to_string(&bundle)?;
        assert!(!serialized.contains(&secret));
        assert!(serialized.contains(REDACTION_MARKER));
        assert!(!serialized.contains("/home/example/private-project"));
        assert!(!serialized.contains("raw_header_value"));
        assert!(!serialized.contains("raw_url_value"));
        assert_eq!(
            bundle.coverage,
            cutokyo_core::redaction::RedactionCoverage::Inspected
        );
        assert!(bundle.excludes.contains(&"prompts".to_owned()));
        assert!(bundle.excludes.contains(&"transcripts".to_owned()));
        assert!(bundle.excludes.contains(&"full_paths".to_owned()));
        Ok(())
    }
}
