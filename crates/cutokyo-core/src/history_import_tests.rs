//! Native-history import tests. Every file is generated here by versioned builders whose
//! shapes follow locally observed (Claude Code 2.1, Codex 0.153-0.160, `OpenCode` 1.18)
//! formats. All content is synthetic; paths, IDs and secrets are explicit sentinels, and
//! every test runs under its own temporary directory instead of the real home.
use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
};

use cutokyo_domain::{CoverageState, Harness, OpenedIn, RunState, SessionId};
use serde_json::{Value, json};

use super::{Application, HistoryImportOptions, HistoryRoots, LocalCore, T3CodeFolders};
use crate::store::{SearchMode, SearchQuery, SearchSort};

type TestResult = Result<(), Box<dyn Error>>;

const CLAUDE_ID: &str = "11111111-aaaa-4bbb-8ccc-000000000001";
const CODEX_ID: &str = "01a00000-0000-7000-8000-000000000001";
// Assembled at runtime so no scanner-shaped literal sits in source. Not a real credential.
fn synthetic_secret() -> String {
    ["ghp_R7mK2pQ9x", "B4nL6vT8wY1sH3jD5gF0c3c2qPK"].concat()
}

struct World {
    dir: tempfile::TempDir,
    roots: HistoryRoots,
    core: LocalCore,
    project: PathBuf,
}

fn open_core(root: &Path) -> Result<LocalCore, Box<dyn Error>> {
    Ok(Application::new().open_local(
        root.join("data/cutokyo.db"),
        root.join("data/spool"),
        crate::store::LockOwner::current("history-import-test", None)?,
    )?)
}

fn world() -> Result<World, Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("work/synthetic-project");
    fs::create_dir_all(&project)?;
    let roots = HistoryRoots {
        claude: root.path().join("claude"),
        codex: root.path().join("codex"),
        opencode: root.path().join("opencode"),
        antigravity: root.path().join("antigravity"),
        t3_code: T3CodeFolders::default(),
    };
    let core = open_core(root.path())?;
    Ok(World {
        dir: root,
        roots,
        core,
        project,
    })
}

/// Marks a transcript as idle long enough for its newest message to be final.
fn settle(path: &Path) -> TestResult {
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .set_modified(old)?;
    Ok(())
}

fn jsonl(values: &[Value]) -> String {
    values.iter().fold(String::new(), |mut text, value| {
        text.push_str(&value.to_string());
        text.push('\n');
        text
    })
}

// --- Claude Code builders (claude-jsonl, version 2.1.x) -----------------------------

fn claude_user(cwd: &Path, uuid: &str, ts: &str, text: &str) -> Value {
    json!({"type":"user","uuid":uuid,"timestamp":ts,"cwd":cwd,"sessionId":CLAUDE_ID,
        "version":"2.1.0","gitBranch":"synthetic-branch","message":{"role":"user","content":text}})
}

fn claude_assistant(cwd: &Path, uuid: &str, ts: &str, text: &str, tool: Option<&str>) -> Value {
    let mut content = vec![json!({"type":"text","text":text})];
    if let Some(tool) = tool {
        content.push(
            json!({"type":"tool_use","id":tool,"name":"Bash","input":{"command":"echo synthetic"}}),
        );
    }
    json!({"type":"assistant","uuid":uuid,"timestamp":ts,"cwd":cwd,"sessionId":CLAUDE_ID,
        "version":"2.1.0","message":{"id":format!("msg_{uuid}"),"model":"synthetic-model","role":"assistant",
        "content":content,"usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":3,"cache_creation_input_tokens":2}}})
}

fn claude_result(cwd: &Path, uuid: &str, ts: &str, tool: &str) -> Value {
    json!({"type":"user","uuid":uuid,"timestamp":ts,"cwd":cwd,"sessionId":CLAUDE_ID,"version":"2.1.0",
        "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":tool,"content":"synthetic output"}]}})
}

fn claude_file(world: &World) -> PathBuf {
    world
        .roots
        .claude
        .join("projects/-synthetic-project")
        .join(format!("{CLAUDE_ID}.jsonl"))
}

fn write_claude(world: &World, lines: &[Value]) -> Result<PathBuf, Box<dyn Error>> {
    let path = claude_file(world);
    fs::create_dir_all(path.parent().ok_or("parent")?)?;
    fs::write(&path, jsonl(lines))?;
    settle(&path)?;
    Ok(path)
}

fn claude_lines(world: &World) -> Vec<Value> {
    let cwd = &world.project;
    vec![
        claude_user(
            cwd,
            "u1",
            "2026-10-01T10:00:00Z",
            "How do I list synthetic files?",
        ),
        claude_assistant(
            cwd,
            "a1",
            "2026-10-01T10:00:05Z",
            "Run the synthetic lister.",
            Some("toolu_1"),
        ),
        claude_result(cwd, "r1", "2026-10-01T10:00:06Z", "toolu_1"),
        json!({"type":"ai-title","aiTitle":"Synthetic listing session","sessionId":CLAUDE_ID}),
        json!({"type":"attachment","uuid":"x1","timestamp":"2026-10-01T10:00:07Z","attachment":{"type":"hook"}}),
    ]
}

// --- Codex builders (codex-rollout, version 0.153.x) ---------------------------------

fn codex_file(world: &World) -> PathBuf {
    world
        .roots
        .codex
        .join("sessions/2026/10/01")
        .join(format!("rollout-2026-10-01T10-00-00-{CODEX_ID}.jsonl"))
}

fn codex_meta(world: &World, version: &str, id: &str, session: &str, source: &Value) -> Value {
    json!({"timestamp":"2026-10-01T10:00:00.000Z","ordinal":0,"type":"session_meta","payload":{
        "id":id,"session_id":session,"timestamp":"2026-10-01T10:00:00.000Z","cwd":world.project,
        "originator":"codex-tui","cli_version":version,"source":source,"thread_source":"user"}})
}

fn codex_item(ordinal: u64, ts: &str, item: &Value) -> Value {
    json!({"timestamp":ts,"ordinal":ordinal,"type":"event_msg","payload":{"type":"item_completed",
        "thread_id":CODEX_ID,"turn_id":"turn-1","item":item,"started_at_ms":1_790_000_000_000_i64,"completed_at_ms":1_790_000_001_000_i64}})
}

fn codex_lines(world: &World, version: &str) -> Vec<Value> {
    vec![
        codex_meta(world, version, CODEX_ID, CODEX_ID, &json!("cli")),
        json!({"timestamp":"2026-10-01T10:00:01.000Z","ordinal":1,"type":"turn_context","payload":{"turn_id":"turn-1","cwd":world.project,"model":"synthetic-codex"}}),
        codex_item(
            2,
            "2026-10-01T10:00:02.000Z",
            &json!({"type":"UserMessage","id":"item-1","content":[{"type":"text","text":"Explain the synthetic build","text_elements":[]}]}),
        ),
        json!({"timestamp":"2026-10-01T10:00:02.100Z","ordinal":3,"type":"response_item","payload":{"type":"message","id":"item-1","role":"user",
            "content":[{"type":"input_text","text":"Explain the synthetic build"}],
            "internal_chat_message_metadata_passthrough":{"turn_id":"turn-1","content_item_kinds":["user.text"]}}}),
        json!({"timestamp":"2026-10-01T10:00:02.200Z","ordinal":4,"type":"response_item","payload":{"type":"message","id":"ctx-1","role":"user",
            "content":[{"type":"input_text","text":"<environment_context>synthetic</environment_context>"}],
            "internal_chat_message_metadata_passthrough":{"turn_id":"turn-1","content_item_kinds":["environments.environment_context"]}}}),
        codex_item(
            5,
            "2026-10-01T10:00:03.000Z",
            &json!({"type":"CommandExecution","id":"cmd-1","command":["echo","synthetic"],"cwd":world.project,"status":"completed","exit_code":0,"aggregated_output":"synthetic"}),
        ),
        codex_item(
            6,
            "2026-10-01T10:00:04.000Z",
            &json!({"type":"AgentMessage","id":"item-2","phase":"final_answer","content":[{"type":"text","text":"The synthetic build uses cargo."}]}),
        ),
        json!({"timestamp":"2026-10-01T10:00:05.000Z","ordinal":7,"type":"event_msg","payload":{"type":"token_count","info":{
            "total_token_usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":20,"reasoning_output_tokens":5,"total_tokens":120},
            "last_token_usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":20,"reasoning_output_tokens":5,"total_tokens":120}}}}),
    ]
}

fn write_codex(world: &World, lines: &[Value]) -> Result<PathBuf, Box<dyn Error>> {
    let path = codex_file(world);
    fs::create_dir_all(path.parent().ok_or("parent")?)?;
    fs::write(&path, jsonl(lines))?;
    Ok(path)
}

// --- OpenCode builder (opencode-sqlite, version 1.18.x) ------------------------------

const OPENCODE_ID: &str = "ses_SYNTHETIC0000000000000001";

fn opencode_db(
    world: &World,
    version: &str,
    drop_column: bool,
) -> Result<rusqlite::Connection, Box<dyn Error>> {
    fs::create_dir_all(&world.roots.opencode)?;
    let path = world.roots.opencode.join("opencode.db");
    let db = rusqlite::Connection::open(path)?;
    db.execute_batch(&format!(
        "CREATE TABLE session(id text PRIMARY KEY, project_id text, parent_id text, directory text NOT NULL, title text NOT NULL, version text NOT NULL, time_created integer NOT NULL, time_updated integer NOT NULL);
         CREATE TABLE message(id text PRIMARY KEY, session_id text NOT NULL, time_created integer NOT NULL, time_updated integer NOT NULL, data text NOT NULL);
         CREATE TABLE part(id text PRIMARY KEY, message_id text NOT NULL, session_id text NOT NULL, time_created integer NOT NULL, {} data text NOT NULL);",
        if drop_column { "" } else { "time_updated integer NOT NULL," }
    ))?;
    db.execute(
        "INSERT INTO session(id, project_id, parent_id, directory, title, version, time_created, time_updated) VALUES (?1,'p',NULL,?2,'Synthetic opencode session',?3,1790000000000,1790000009000)",
        rusqlite::params![OPENCODE_ID, world.project.to_string_lossy(), version],
    )?;
    Ok(db)
}

fn opencode_add(
    db: &rusqlite::Connection,
    message: &str,
    part: &str,
    role: &str,
    text: &str,
    at: i64,
) -> TestResult {
    db.execute(
        "INSERT OR IGNORE INTO message(id, session_id, time_created, time_updated, data) VALUES (?1,?2,?3,?3,?4)",
        rusqlite::params![message, OPENCODE_ID, at, json!({"role":role,"modelID":"synthetic-model"}).to_string()],
    )?;
    let columns = if db.prepare("SELECT time_updated FROM part LIMIT 0").is_ok() {
        "INSERT INTO part(id, message_id, session_id, time_created, time_updated, data) VALUES (?1,?2,?3,?4,?4,?5)"
    } else {
        "INSERT INTO part(id, message_id, session_id, time_created, data) VALUES (?1,?2,?3,?4,?5)"
    };
    db.execute(
        columns,
        rusqlite::params![
            part,
            message,
            OPENCODE_ID,
            at,
            json!({"type":"text","text":text}).to_string()
        ],
    )?;
    db.execute("UPDATE session SET time_updated=?1", [at + 1])?;
    Ok(())
}

// --- helpers -------------------------------------------------------------------------

// --- Antigravity builder (agy transcript_full.jsonl + conversation_summaries.db) -------

const AGY_ID: &str = "9f527842-abfa-4325-8156-185987a7c4c9";
const AGY_SUBAGENT_ID: &str = "0b0b0b0b-abfa-4325-8156-185987a7c4c9";

fn agy_transcript(world: &World, id: &str, lines: &[Value]) -> TestResult {
    let path = world
        .roots
        .antigravity
        .join("brain")
        .join(id)
        .join(crate::adapters::history::antigravity::TRANSCRIPT);
    fs::create_dir_all(path.parent().ok_or("parent")?)?;
    fs::write(&path, jsonl(lines))?;
    settle(&path)
}

fn agy_index(world: &World) -> TestResult {
    let db = rusqlite::Connection::open(world.roots.antigravity.join("conversation_summaries.db"))?;
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', workspace_uris TEXT NOT NULL DEFAULT '[]', parent_conversation_id TEXT NOT NULL DEFAULT '', last_modified_time INTEGER NOT NULL DEFAULT 0)",
    )?;
    let workspace = serde_json::to_string(&[format!("file://{}", world.project.display())])?;
    db.execute(
        "INSERT INTO conversation_summaries (conversation_id, workspace_uris) VALUES (?1, ?2)",
        rusqlite::params![AGY_ID, workspace],
    )?;
    db.execute(
        "INSERT INTO conversation_summaries (conversation_id, parent_conversation_id) VALUES (?1, ?2)",
        rusqlite::params![AGY_SUBAGENT_ID, AGY_ID],
    )?;
    Ok(())
}

fn agy_lines() -> Vec<Value> {
    let step = |index: u64, kind: &str, extra: Value| {
        let mut line = json!({
            "step_index": index, "source": "SYSTEM", "type": kind, "status": "DONE",
            "created_at": format!("2026-12-10T21:28:{:02}-03:00", 40 + index),
        });
        if let (Some(line), Some(extra)) = (line.as_object_mut(), extra.as_object()) {
            line.extend(extra.clone());
        }
        line
    };
    vec![
        step(
            0,
            "USER_INPUT",
            json!({"content": "<USER_REQUEST>\nList the agyfixture files\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nlocal time\n</ADDITIONAL_METADATA>"}),
        ),
        step(
            1,
            "PLANNER_RESPONSE",
            json!({
                "content": "", "model": "gemini-4-hydrogen-low",
                "input_tokens": 100, "cache_read_tokens": 900, "output_tokens": 20,
                "tool_calls": [
                    {"name": "run_command", "args": {"CommandLine": "ls"}},
                    {"name": "run_command", "args": {"CommandLine": "ls /missing"}},
                ],
            }),
        ),
        step(
            2,
            "GENERIC",
            json!({"content": "Created At: now\nCompleted At: now\nCommand exited with code 0.\n\nCommand output:\na.txt"}),
        ),
        step(
            3,
            "GENERIC",
            json!({"content": "Created At: now\nCompleted At: now\nCommand exited with code 2.\n\nCommand output:\nls: no"}),
        ),
        step(
            4,
            "PLANNER_RESPONSE",
            json!({
                "content": "Found agyfixture a.txt", "model": "gemini-4-hydrogen-low",
                "input_tokens": 50, "output_tokens": 5,
            }),
        ),
    ]
}

fn run(world: &World, harnesses: &[Harness]) -> Result<super::HistoryImportReport, Box<dyn Error>> {
    Ok(world.core.import_native_history(
        &world.roots,
        &HistoryImportOptions::unbounded(harnesses.to_vec()),
    )?)
}

fn totals(report: &super::HistoryImportReport) -> (u64, u64) {
    (
        report
            .harnesses
            .iter()
            .map(|h| h.observations_inserted)
            .sum(),
        report
            .harnesses
            .iter()
            .map(|h| h.observations_duplicate)
            .sum(),
    )
}

fn find(world: &World, text: &str) -> Result<Vec<crate::store::SearchResult>, Box<dyn Error>> {
    Ok(world.core.search(&SearchQuery {
        session_id: None,
        text: Some(text.to_owned()),
        project: None,
        branch: None,
        harness: None,
        opened_in: None,
        from: None,
        until: None,
        tool: None,
        skill: None,
        agent: None,
        limit: 20,
        offset: 0,
        mode: SearchMode::Terms,
        sort: SearchSort::Newest,
    })?)
}

fn all(world: &World) -> Result<Vec<crate::store::SearchResult>, Box<dyn Error>> {
    Ok(world
        .core
        .search_page(&SearchQuery {
            session_id: None,
            text: None,
            project: None,
            branch: None,
            harness: None,
            opened_in: None,
            from: None,
            until: None,
            tool: None,
            skill: None,
            agent: None,
            limit: 50,
            offset: 0,
            mode: SearchMode::Terms,
            sort: SearchSort::Newest,
        })?
        .sessions)
}

fn live_claude_message(cwd: &Path) -> Result<cutokyo_domain::RawObservation, Box<dyn Error>> {
    use cutokyo_domain::{
        CaptureChannel, Confidence, Coverage, NativeIdentity, ObservationId, RawObservation,
        SourceProvenance, Timestamp,
    };
    Ok(RawObservation {
        observation_id: ObservationId::parse("obs:test:live:u1")?,
        harness: Harness::ClaudeCode,
        observed_at: Timestamp::parse("2026-10-01T10:00:00Z")?,
        kind: "claude.hook.UserPromptSubmit".to_owned(),
        source: SourceProvenance {
            channel: CaptureChannel::HookOrPlugin,
            captured_at: Timestamp::parse("2026-10-01T10:00:00Z")?,
            native: NativeIdentity {
                event_id: Some("hook-u1".to_owned()),
                resume_id: Some(CLAUDE_ID.to_owned()),
                session_key: CLAUDE_ID.to_owned(),
                sequence: None,
            },
            parser_version: "claude-hook-v1".to_owned(),
            confidence: Confidence::Observed,
            coverage: Coverage {
                state: CoverageState::Complete,
                scope: "synthetic live hook".to_owned(),
                gaps: vec![],
            },
        },
        payload: json!({
            "session_id": CLAUDE_ID, "role": "user", "text": "How do I list synthetic files?",
            "native_message_id": "u1", "message_id": "message:live:u1",
            "message_created_at": "2026-10-01T10:00:00Z", "project_path": cwd,
        }),
    })
}

// --- tests ---------------------------------------------------------------------------

#[test]
fn first_import_projects_all_three_harnesses_searchable_and_resumable() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let db = opencode_db(&world, "1.18.28", false)?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "Draft a synthetic opencode plan",
        1_790_000_001_000,
    )?;
    opencode_add(
        &db,
        "msg_2",
        "prt_2",
        "assistant",
        "The synthetic plan has three steps",
        1_790_000_002_000,
    )?;
    drop(db);

    let report = run(&world, &[])?;
    assert!(report.complete);
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 3, "one session per harness");
    for harness in [Harness::ClaudeCode, Harness::Codex, Harness::OpenCode] {
        let session = sessions
            .iter()
            .find(|s| s.harness == harness)
            .ok_or("session missing")?;
        // Exact native resume target, never a reconstructed or nearby ID.
        let expected = match harness {
            Harness::ClaudeCode => CLAUDE_ID,
            Harness::Codex => CODEX_ID,
            Harness::OpenCode => OPENCODE_ID,
            Harness::Antigravity => AGY_ID,
        };
        assert_eq!(session.native_resume_id.as_deref(), Some(expected));
        let plan = world.core.resume_plan(session.session_id.as_str())?;
        assert_eq!(plan.native_resume_id, expected);
        assert_eq!(
            plan.working_directory.as_deref(),
            Some(world.project.as_path())
        );
        assert!(plan.arguments.iter().any(|argument| argument == expected));
        assert_eq!(
            session.provenance.channel,
            cutokyo_domain::CaptureChannel::LocalState
        );
        assert_ne!(session.provenance.coverage.state, CoverageState::Complete);
    }
    assert_eq!(find(&world, "lister")?.len(), 1);
    assert_eq!(find(&world, "cargo")?.len(), 1);
    assert_eq!(find(&world, "opencode plan")?.len(), 1);
    let claude = sessions
        .iter()
        .find(|s| s.harness == Harness::ClaudeCode)
        .ok_or("claude")?;
    assert_eq!(claude.title.as_deref(), Some("Synthetic listing session"));
    assert_eq!(claude.branch.as_deref(), Some("synthetic-branch"));
    let detail = world
        .core
        .session_detail(claude.session_id.as_str())?
        .ok_or("detail")?;
    assert_eq!(detail.messages.len(), 2);
    assert_eq!(detail.tool_calls.len(), 1);
    assert_eq!(detail.tool_calls[0].tool_name, "Bash");
    let usage = world.core.usage(&claude.session_id)?;
    assert_eq!(
        (
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_tokens,
            usage.cache_write_tokens
        ),
        (Some(15), Some(5), Some(3), Some(2)),
        "input is total input: fresh 10 + cache read 3 + cache write 2"
    );
    // Codex: environment context is not conversation; the user turn merges to one message.
    let codex = sessions
        .iter()
        .find(|s| s.harness == Harness::Codex)
        .ok_or("codex")?;
    let detail = world
        .core
        .session_detail(codex.session_id.as_str())?
        .ok_or("detail")?;
    assert_eq!(
        detail.messages.len(),
        2,
        "{:?}",
        detail.messages.iter().map(|m| &m.text).collect::<Vec<_>>()
    );
    let usage = world.core.usage(&codex.session_id)?;
    assert_eq!(
        (usage.input_tokens, usage.cache_read_tokens),
        (Some(100), Some(40)),
        "Codex input already includes its cached tokens"
    );
    Ok(())
}

#[test]
fn reimport_is_idempotent_and_skips_unchanged_sources() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let first = run(&world, &[])?;
    let (inserted, _) = totals(&first);
    assert!(inserted > 0);
    let before = world.core.diagnostic_row_counts()?;
    let second = run(&world, &[])?;
    assert_eq!(
        totals(&second),
        (0, 0),
        "unchanged sources are not even read"
    );
    assert_eq!(second.bytes_read, 0);
    assert_eq!(second.harnesses.iter().map(|h| h.unchanged).sum::<u64>(), 2);
    assert_eq!(world.core.diagnostic_row_counts()?, before);
    // Even if the cursor were lost, deterministic identities make a full re-read a no-op.
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    connection.execute("DELETE FROM history_import_sources", [])?;
    drop(connection);
    let third = run(&world, &[])?;
    assert_eq!(totals(&third).0, 0);
    assert!(totals(&third).1 > 0);
    assert_eq!(world.core.diagnostic_row_counts()?, before);
    Ok(())
}

#[test]
fn a_thread_renamed_after_its_import_takes_the_new_name() -> TestResult {
    let world = world()?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    agy_transcript(&world, AGY_ID, &agy_lines())?;
    agy_index(&world)?;
    run(&world, &[])?;
    let titles = |world: &World| -> Result<Vec<String>, Box<dyn Error>> {
        let mut titles = all(world)?
            .into_iter()
            .filter_map(|session| session.title)
            .collect::<Vec<_>>();
        titles.sort();
        Ok(titles)
    };
    assert_eq!(
        titles(&world)?,
        ["Explain the synthetic build", "List the agyfixture files"]
    );
    let messages = world.core.diagnostic_row_counts()?.messages;

    // Both agents keep names outside the transcript, which stays untouched.
    fs::write(
        world.roots.codex.join("session_index.jsonl"),
        jsonl(&[json!({"id":CODEX_ID,"thread_name":"Build tour"})]),
    )?;
    rusqlite::Connection::open(world.roots.antigravity.join("conversation_summaries.db"))?
        .execute(
            "UPDATE conversation_summaries SET title='Fixture tour' WHERE conversation_id=?1",
            [AGY_ID],
        )?;
    // Facts of one session are ordered by whole seconds.
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    run(&world, &[])?;
    assert_eq!(titles(&world)?, ["Build tour", "Fixture tour"]);
    assert_eq!(world.core.diagnostic_row_counts()?.messages, messages);

    let again = run(&world, &[])?;
    assert_eq!(totals(&again), (0, 0));
    assert_eq!(again.harnesses.iter().map(|h| h.scanned).sum::<u64>(), 0);
    Ok(())
}

/// Names one Codex thread; Codex appends to its index and the last line counts.
fn name_codex(world: &World, id: &str, name: &str) -> TestResult {
    fs::create_dir_all(&world.roots.codex)?;
    let mut index = OpenOptions::new()
        .create(true)
        .append(true)
        .open(world.roots.codex.join("session_index.jsonl"))?;
    index.write_all(jsonl(&[json!({"id":id,"thread_name":name})]).as_bytes())?;
    // Facts of one session are ordered by whole seconds.
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    Ok(())
}

fn name_agy(world: &World, name: &str) -> TestResult {
    rusqlite::Connection::open(world.roots.antigravity.join("conversation_summaries.db"))?
        .execute(
            "UPDATE conversation_summaries SET title=?1 WHERE conversation_id=?2",
            [name, AGY_ID],
        )?;
    Ok(())
}

/// The names stored, in order, and how many transcripts the import visited.
type NamesAndVisits = (Vec<Option<String>>, u64);

fn names_after_import(world: &World) -> Result<NamesAndVisits, Box<dyn Error>> {
    let report = run(world, &[])?;
    let mut names = all(world)?
        .into_iter()
        .map(|session| session.title)
        .collect::<Vec<_>>();
    names.sort();
    Ok((names, report.harnesses.iter().map(|h| h.scanned).sum()))
}

fn named(names: &[&str]) -> Vec<Option<String>> {
    names.iter().map(|name| Some((*name).to_owned())).collect()
}

#[test]
fn a_thread_imported_without_any_name_takes_the_one_it_gets_later() -> TestResult {
    let world = world()?;
    // No typed text to name either one by.
    let mut lines = codex_lines(&world, "0.153.4");
    lines.drain(2..4);
    write_codex(&world, &lines)?;
    agy_transcript(&world, AGY_ID, &agy_lines()[1..])?;
    agy_index(&world)?;
    assert_eq!(names_after_import(&world)?, (vec![None, None], 2));
    assert_eq!(names_after_import(&world)?.1, 0);
    let messages = world.core.diagnostic_row_counts()?.messages;

    for (codex, agy) in [
        ("Build tour", "Fixture tour"),
        ("Build walk", "Fixture walk"),
    ] {
        name_agy(&world, agy)?;
        name_codex(&world, CODEX_ID, codex)?;
        assert_eq!(names_after_import(&world)?, (named(&[codex, agy]), 2));
        assert_eq!(names_after_import(&world)?.1, 0);
    }

    // A cleared name is not a new one.
    name_agy(&world, "")?;
    name_codex(&world, CODEX_ID, " ")?;
    assert_eq!(
        names_after_import(&world)?,
        (named(&["Build walk", "Fixture walk"]), 0)
    );
    assert_eq!(world.core.diagnostic_row_counts()?.messages, messages);
    Ok(())
}

#[test]
fn a_thread_cut_off_in_its_last_line_still_follows_its_name() -> TestResult {
    let world = world()?;
    let rollout = write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    agy_transcript(&world, AGY_ID, &agy_lines())?;
    agy_index(&world)?;
    let conversation = world
        .roots
        .antigravity
        .join("brain")
        .join(AGY_ID)
        .join(crate::adapters::history::antigravity::TRANSCRIPT);
    for path in [&rollout, &conversation] {
        OpenOptions::new()
            .append(true)
            .open(path)?
            .write_all(b"{\"timestamp\":\"2026-")?;
    }
    name_agy(&world, "Fixture tour")?;
    name_codex(&world, CODEX_ID, "Build tour")?;
    let tour = named(&["Build tour", "Fixture tour"]);
    assert_eq!(names_after_import(&world)?, (tour.clone(), 2));
    let messages = world.core.diagnostic_row_counts()?.messages;

    name_agy(&world, "Fixture walk")?;
    name_codex(&world, CODEX_ID, "Build walk")?;
    let walk = named(&["Build walk", "Fixture walk"]);
    assert_eq!(names_after_import(&world)?, (walk.clone(), 2));
    assert_eq!(names_after_import(&world)?, (walk.clone(), 0));

    // What an earlier version left after the schema 9 walk: the right name in the session
    // and none next to the cursor. One visit learns it, and a later name is followed.
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    connection.execute(
        "UPDATE history_import_sources SET meta_json=json_remove(meta_json, '$.emitted_title')",
        [],
    )?;
    assert_eq!(names_after_import(&world)?, (walk.clone(), 2));
    assert_eq!(names_after_import(&world)?, (walk, 0));
    name_agy(&world, "Fixture tour")?;
    name_codex(&world, CODEX_ID, "Build tour")?;
    assert_eq!(names_after_import(&world)?, (tour.clone(), 2));
    assert_eq!(names_after_import(&world)?, (tour, 0));
    assert_eq!(world.core.diagnostic_row_counts()?.messages, messages);
    Ok(())
}

#[test]
fn only_a_renamed_thread_is_visited() -> TestResult {
    let world = world()?;
    let id = |index: usize| format!("01a00000-0000-7000-8000-{index:012}");
    let folder = world.roots.codex.join("sessions/2026/10/01");
    fs::create_dir_all(&folder)?;
    let subagent = json!({"subagent":{"thread_spawn":{"parent_thread_id":id(0)}}});
    for index in 0..8 {
        let mut lines = codex_lines(&world, "0.153.4");
        // 6 belongs to thread 0; 7 is a subagent that does not say whose.
        let (source, owner) = match index {
            6 => (&subagent, id(0)),
            7 => (&subagent, id(7)),
            _ => (&json!("cli"), id(index)),
        };
        lines[0] = codex_meta(&world, "0.153.4", &id(index), &owner, source);
        let name = format!("rollout-2026-10-01T10-00-00-{}.jsonl", id(index));
        fs::write(folder.join(name), jsonl(&lines))?;
    }
    let scanned = || -> Result<u64, Box<dyn Error>> {
        Ok(run(&world, &[Harness::Codex])?.harnesses[0].scanned)
    };
    assert_eq!(scanned()?, 8);
    let messages = world.core.diagnostic_row_counts()?.messages;
    assert_eq!(scanned()?, 0, "threads outside the index stay unread");
    // Subagent threads are not sessions: a name for one has nowhere to go.
    for index in [1, 4, 6, 7] {
        name_codex(&world, &id(index), &format!("Named {index}"))?;
    }
    assert_eq!(scanned()?, 2);
    assert_eq!(scanned()?, 0);
    assert_eq!(world.core.diagnostic_row_counts()?.messages, messages);
    Ok(())
}

#[test]
fn a_session_opened_with_a_command_is_named_by_what_was_typed() -> TestResult {
    for (text, title) in [
        (
            "<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>src please</command-args>",
            "/review src please",
        ),
        (
            "<command-name>/init</command-name>\n<command-message>init</command-message>\n<command-args></command-args>",
            "/init",
        ),
        ("<command-line> is my topic", "<command-line> is my topic"),
    ] {
        let world = world()?;
        write_claude(
            &world,
            &[
                claude_user(&world.project, "u1", "2026-10-01T10:00:00Z", text),
                claude_assistant(&world.project, "a1", "2026-10-01T10:00:05Z", "Done.", None),
            ],
        )?;
        run(&world, &[Harness::ClaudeCode])?;
        assert_eq!(all(&world)?[0].title.as_deref(), Some(title));
    }
    Ok(())
}

#[test]
fn a_session_named_by_its_first_prompt_ends_at_a_whole_word() -> TestResult {
    // Both limits, 120 and 200 for `OpenCode`, fall inside "résumé".
    let prompt = |words: usize| format!("{}résumé, then stop", "word ".repeat(words));
    let world = world()?;
    write_claude(
        &world,
        &[
            claude_user(&world.project, "u1", "2026-10-01T10:00:00Z", &prompt(23)),
            claude_assistant(&world.project, "a1", "2026-10-01T10:00:05Z", "Done.", None),
        ],
    )?;
    write_codex(
        &world,
        &[
            codex_meta(&world, "0.153.4", CODEX_ID, CODEX_ID, &json!("cli")),
            codex_item(
                1,
                "2026-10-01T10:00:02.000Z",
                &json!({"type":"UserMessage","id":"item-1","content":[{"type":"text","text":prompt(23),"text_elements":[]}]}),
            ),
        ],
    )?;
    let mut lines = agy_lines();
    lines[0]["content"] = json!(format!("<USER_REQUEST>\n{}\n</USER_REQUEST>", prompt(23)));
    agy_transcript(&world, AGY_ID, &lines)?;
    agy_index(&world)?;
    let db = opencode_db(&world, "1.18.28", false)?;
    db.execute(
        "UPDATE session SET title = 'New session - 2026-12-10T06:32:35.975Z'",
        [],
    )?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        &prompt(39),
        1_790_000_001_000,
    )?;
    drop(db);

    run(&world, &[])?;
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 4);
    for session in sessions {
        let words = if session.harness == Harness::OpenCode {
            39
        } else {
            23
        };
        assert_eq!(
            session.title,
            Some(format!("{}…", "word ".repeat(words).trim_end())),
            "{:?}",
            session.harness
        );
    }
    Ok(())
}

#[test]
fn growing_transcript_imports_only_appended_lines() -> TestResult {
    let world = world()?;
    let path = write_claude(&world, &claude_lines(&world))?;
    run(&world, &[Harness::ClaudeCode])?;
    let before = world.core.diagnostic_row_counts()?;
    let mut file = OpenOptions::new().append(true).open(&path)?;
    write!(
        file,
        "{}",
        jsonl(&[claude_user(
            &world.project,
            "u2",
            "2026-10-01T10:05:00Z",
            "And the synthetic follow-up?"
        )])
    )?;
    drop(file);
    let report = run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(report.harnesses[0].scanned, 1);
    assert!(
        report.bytes_read < fs::metadata(&path)?.len(),
        "only the appended bytes are read"
    );
    assert_eq!(
        world.core.diagnostic_row_counts()?.messages,
        before.messages + 1
    );
    assert_eq!(find(&world, "follow-up")?.len(), 1);
    Ok(())
}

#[test]
fn partial_trailing_line_waits_then_imports_once_complete() -> TestResult {
    let world = world()?;
    let path = write_claude(&world, &claude_lines(&world))?;
    let appended = claude_user(
        &world.project,
        "u3",
        "2026-10-01T10:06:00Z",
        "Half written synthetic line",
    )
    .to_string();
    let (head, tail) = appended.split_at(appended.len() / 2);
    let mut file = OpenOptions::new().append(true).open(&path)?;
    write!(file, "{head}")?;
    run(&world, &[Harness::ClaudeCode])?;
    assert!(
        find(&world, "Half")?.is_empty(),
        "an unterminated fragment is never consumed"
    );
    let sources = world.core.queries().history_import_status()?;
    assert_eq!(
        sources
            .sources
            .iter()
            .map(|s| s.malformed_lines)
            .sum::<u64>(),
        0
    );
    writeln!(file, "{tail}")?;
    drop(file);
    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(find(&world, "Half written")?.len(), 1);
    Ok(())
}

#[test]
fn complete_but_malformed_line_is_kept_raw_without_corrupting_the_projection() -> TestResult {
    let world = world()?;
    let path = write_claude(&world, &claude_lines(&world))?;
    let mut file = OpenOptions::new().append(true).open(&path)?;
    writeln!(file, "{{\"type\":\"user\", this is not json")?;
    write!(
        file,
        "{}",
        jsonl(&[claude_user(
            &world.project,
            "u4",
            "2026-10-01T10:07:00Z",
            "After the broken line"
        )])
    )?;
    drop(file);
    let report = run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(report.harnesses[0].malformed_lines, 1);
    assert_eq!(find(&world, "After the broken line")?.len(), 1);
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let kept: String = connection.query_row(
        "SELECT payload_json FROM raw_observations WHERE kind='claude.history.line'",
        [],
        |row| row.get(0),
    )?;
    assert!(kept.contains("raw_hex_prefix") && kept.contains("not_json"));
    let projected: i64 = connection.query_row(
        "SELECT count(*) FROM messages WHERE text LIKE '%not json%'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(projected, 0);
    Ok(())
}

#[test]
fn rewritten_transcript_restarts_instead_of_trusting_a_stale_offset() -> TestResult {
    let world = world()?;
    let path = write_claude(&world, &claude_lines(&world))?;
    run(&world, &[Harness::ClaudeCode])?;
    // Same length prefix, different bytes: the stored tail digest no longer matches.
    let replaced = jsonl(&[
        claude_user(
            &world.project,
            "u9",
            "2026-10-02T09:00:00Z",
            "Replacement synthetic conversation starts here",
        ),
        claude_user(
            &world.project,
            "u10",
            "2026-10-02T09:01:00Z",
            "A second replacement synthetic message",
        ),
        claude_user(
            &world.project,
            "u11",
            "2026-10-02T09:02:00Z",
            "A third replacement synthetic message",
        ),
        claude_user(
            &world.project,
            "u12",
            "2026-10-02T09:03:00Z",
            "A fourth replacement synthetic message",
        ),
    ]);
    fs::write(&path, replaced)?;
    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(find(&world, "Replacement")?.len(), 1);
    Ok(())
}

#[test]
fn unknown_versions_reduce_coverage_and_never_guess() -> TestResult {
    let world = world()?;
    let cwd = world.project.clone();
    let mut future = claude_lines(&world);
    for line in &mut future {
        if line.get("version").is_some() {
            line["version"] = json!("9.0.0");
        }
    }
    future.push(
        json!({"type":"holo-record","payload":{"quantum":true},"sessionId":CLAUDE_ID,"cwd":cwd}),
    );
    write_claude(&world, &future)?;
    write_codex(&world, &codex_lines(&world, "99.1.0"))?;
    let bad = opencode_db(&world, "9.9.9", false)?;
    opencode_add(
        &bad,
        "msg_1",
        "prt_1",
        "user",
        "Future opencode text",
        1_790_000_001_000,
    )?;
    drop(bad);
    let report = run(
        &world,
        &[Harness::ClaudeCode, Harness::Codex, Harness::OpenCode],
    )?;
    let sessions = all(&world)?;
    for session in &sessions {
        assert_eq!(
            session.provenance.coverage.state,
            CoverageState::UnknownVersion,
            "{:?}",
            session.harness
        );
        assert!(
            session
                .provenance
                .coverage
                .gaps
                .iter()
                .any(|gap| gap.contains("outside the observed"))
        );
    }
    // Claude/OpenCode keep message text only; tools are not guessed from unknown shapes.
    let claude = sessions
        .iter()
        .find(|s| s.harness == Harness::ClaudeCode)
        .ok_or("claude")?;
    let detail = world
        .core
        .session_detail(claude.session_id.as_str())?
        .ok_or("detail")?;
    assert!(detail.tool_calls.is_empty());
    assert!(detail.messages.len() >= 2);
    assert!(
        report
            .harnesses
            .iter()
            .all(|h| h.coverage.contains_key("unknown_version"))
    );
    Ok(())
}

#[test]
fn opencode_layout_drift_is_reported_as_unsupported_and_nothing_is_imported() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.18.28", true)?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "Never imported",
        1_790_000_001_000,
    )?;
    drop(db);
    let report = run(&world, &[Harness::OpenCode])?;
    let opencode = &report.harnesses[0];
    assert_eq!(opencode.unsupported, 1);
    assert!(
        opencode
            .notes
            .iter()
            .any(|note| note.contains("time_updated"))
    );
    assert!(all(&world)?.is_empty());
    Ok(())
}

#[test]
fn opencode_subordinate_sessions_are_not_listed() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.18.28", false)?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "Top level request",
        1_790_000_001_000,
    )?;
    db.execute(
        "INSERT INTO session(id, project_id, parent_id, directory, title, version, time_created, time_updated) VALUES ('ses_CHILD','p',?1,'/x','child','1.18.28',1,2)",
        [OPENCODE_ID],
    )?;
    drop(db);
    let report = run(&world, &[Harness::OpenCode])?;
    assert_eq!(report.harnesses[0].skipped_subagent, 1);
    assert_eq!(all(&world)?.len(), 1);
    Ok(())
}

#[test]
fn opencode_growth_imports_new_parts_without_rereading_old_ones() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.18.28", false)?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "First opencode question",
        1_790_000_001_000,
    )?;
    run(&world, &[Harness::OpenCode])?;
    let before = world.core.diagnostic_row_counts()?;
    opencode_add(
        &db,
        "msg_2",
        "prt_2",
        "assistant",
        "Later opencode answer",
        1_790_000_005_000,
    )?;
    let report = run(&world, &[Harness::OpenCode])?;
    assert_eq!(report.harnesses[0].scanned, 1);
    assert_eq!(
        world.core.diagnostic_row_counts()?.messages,
        before.messages + 1
    );
    assert_eq!(find(&world, "Later")?.len(), 1);
    Ok(())
}

#[test]
fn codex_thread_id_is_the_resume_target_and_subagent_threads_are_not_sessions() -> TestResult {
    let world = world()?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let child = "01a00000-0000-7000-8000-0000000000c1";
    let path = world.roots.codex.join(format!(
        "sessions/2026/10/01/rollout-2026-10-01T10-00-00-{child}.jsonl"
    ));
    fs::write(
        &path,
        jsonl(&[
            codex_meta(
                &world,
                "0.153.4",
                child,
                CODEX_ID,
                &json!({"subagent":{"thread_spawn":{"parent_thread_id":CODEX_ID}}}),
            ),
            codex_item(
                1,
                "2026-10-01T10:00:02.000Z",
                &json!({"type":"UserMessage","id":"c","content":[{"type":"text","text":"subagent chatter"}]}),
            ),
        ]),
    )?;
    let report = run(&world, &[Harness::Codex])?;
    assert_eq!(report.harnesses[0].discovered, 2);
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].native_resume_id.as_deref(), Some(CODEX_ID));
    assert!(find(&world, "chatter")?.is_empty());
    Ok(())
}

fn codex_tokens(ts: &str, last: u64, total: u64) -> Value {
    let usage = |n: u64| json!({"input_tokens":n,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0,"total_tokens":n+1});
    json!({"timestamp":ts,"type":"event_msg","payload":{"type":"token_count","info":{
        "last_token_usage":usage(last),"total_token_usage":usage(total)}}})
}

#[test]
fn codex_subagent_usage_counts_toward_its_session_without_fork_copies() -> TestResult {
    let world = world()?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let child = "01a00000-0000-7000-8000-0000000000c1";
    let mut header = codex_meta(
        &world,
        "0.153.4",
        child,
        CODEX_ID,
        &json!({"subagent":{"thread_spawn":{"parent_thread_id":CODEX_ID}}}),
    );
    header["payload"]["forked_from_id"] = json!(CODEX_ID);
    fs::write(
        world.roots.codex.join(format!(
            "sessions/2026/10/01/rollout-2026-10-01T10-00-00-{child}.jsonl"
        )),
        jsonl(&[
            header,
            // Copied from the parent within the fork's burst: not this thread's usage.
            codex_tokens("2026-10-01T10:00:00.040Z", 100, 100),
            codex_tokens("2026-10-01T10:00:30.000Z", 7, 107),
        ]),
    )?;
    run(&world, &[Harness::Codex])?;
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 1, "a subagent thread is not a session");
    let usage = world.core.usage(&sessions[0].session_id)?;
    assert_eq!(usage.input_tokens, Some(100 + 7));
    assert_eq!(usage.output_tokens, Some(20 + 1));

    world.core.delete_session(&sessions[0].session_id)?;
    run(&world, &[Harness::Codex])?;
    assert!(
        all(&world)?.is_empty(),
        "a subagent thread does not revive its deleted session"
    );
    Ok(())
}

#[test]
fn claude_subagent_usage_counts_toward_its_parent_session_only() -> TestResult {
    let world = world()?;
    let cwd = world.project.clone();
    let assistant = |id: &str, ts: &str, input: u64| {
        json!({"type":"assistant","uuid":id,"timestamp":ts,"cwd":cwd,"sessionId":CLAUDE_ID,"version":"2.1.0",
            "message":{"id":id,"model":"synthetic-model","role":"assistant",
            "content":[{"type":"text","text":format!("{id} chatter")}],
            "usage":{"input_tokens":input,"output_tokens":3,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}})
    };
    let parent = write_claude(
        &world,
        &[
            claude_user(&cwd, "u1", "2026-10-01T10:00:00Z", "top level request"),
            assistant("msg_top", "2026-10-01T10:00:01Z", 10),
        ],
    )?;
    settle(&parent)?;
    let session_dir = parent.with_extension("");
    let agents = session_dir.join("subagents");
    let nested = agents.join("workflows/run-1");
    fs::create_dir_all(&nested)?;
    let direct = agents.join("agent-a1.jsonl");
    let workflow = nested.join("agent-a2.jsonl");
    fs::write(
        &direct,
        jsonl(&[assistant("msg_sub", "2026-10-01T10:00:02Z", 20)]),
    )?;
    fs::write(
        &workflow,
        jsonl(&[assistant("msg_flow", "2026-10-01T10:00:03Z", 40)]),
    )?;
    settle(&direct)?;
    settle(&workflow)?;

    run(&world, &[Harness::ClaudeCode])?;
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 1, "a subagent transcript is not a session");
    assert_eq!(sessions[0].title.as_deref(), Some("top level request"));
    let usage = world.core.usage(&sessions[0].session_id)?;
    assert_eq!(usage.input_tokens, Some(10 + 20 + 40));
    assert_eq!(usage.output_tokens, Some(9));
    assert!(!find(&world, "msg_top")?.is_empty());
    assert!(find(&world, "msg_sub")?.is_empty(), "only usage is read");

    run(&world, &[Harness::ClaudeCode])?;
    let usage = world.core.usage(&sessions[0].session_id)?;
    assert_eq!(usage.input_tokens, Some(70), "a re-import changes nothing");
    Ok(())
}

const P1: &str = "22222222-aaaa-4bbb-8ccc-000000000001";
const P2: &str = "22222222-aaaa-4bbb-8ccc-000000000002";

fn prompted(mut line: Value, prompt: &str) -> Value {
    line["promptId"] = json!(prompt);
    line
}

type TurnRow = (Option<String>, i64, String, Option<String>);

fn turn_rows(world: &World) -> Result<Vec<TurnRow>, Box<dyn Error>> {
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let mut statement = connection.prepare(
        "SELECT native_turn_id, sequence, started_at, ended_at FROM turns ORDER BY sequence",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

type AgentRunRow = (
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    String,
);

fn agent_run_rows(world: &World) -> Result<Vec<AgentRunRow>, Box<dyn Error>> {
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let mut statement = connection.prepare(
        "SELECT agent_run_id, session_id, agent_name, started_at, ended_at, state FROM agent_runs",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// `(role or tool name, native turn)`.
type TurnLink = (String, Option<String>);

/// The turn of every message and tool call, oldest first.
fn turn_links(world: &World) -> Result<Vec<TurnLink>, Box<dyn Error>> {
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let mut statement = connection.prepare(
        "SELECT kind, t.native_turn_id FROM (
             SELECT role AS kind, turn_id, created_at_epoch AS at FROM messages
             UNION ALL SELECT tool_name, turn_id, started_at_epoch FROM tool_calls
         ) x LEFT JOIN turns t USING (turn_id) ORDER BY at, kind",
    )?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// `(text, author)`.
type Authored = (Option<String>, Option<String>);

/// Every message a user role carries, oldest first.
fn authors(world: &World) -> Result<Vec<Authored>, Box<dyn Error>> {
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let mut statement = connection.prepare(
        "SELECT text, author FROM messages WHERE role='user' ORDER BY created_at_epoch, rowid",
    )?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// One Claude session whose prompts come from a person, scripts and the harness.
fn write_mixed_prompts(world: &World) -> TestResult {
    let cwd = world.project.clone();
    let from = |id: &str, at: &str, text: &str, fields: Value| {
        let mut line = prompted(claude_user(&cwd, id, at, text), id);
        for (key, value) in fields.as_object().into_iter().flatten() {
            line[key] = value.clone();
        }
        line
    };
    let mut ended = claude_user(&cwd, "e1", "2026-10-01T10:00:09Z", "");
    ended["type"] = json!("system");
    ended["subtype"] = json!("turn_duration");
    write_claude(
        world,
        &[
            from(
                "u1",
                "2026-10-01T10:00:00Z",
                "typed",
                json!({"promptSource":"typed"}),
            ),
            claude_assistant(&cwd, "a1", "2026-10-01T10:00:08Z", "done", None),
            ended,
            from(
                "u2",
                "2026-10-01T10:01:00Z",
                "from a script",
                json!({"promptSource":"sdk"}),
            ),
            from(
                "u3",
                "2026-10-01T10:02:00Z",
                "<task-notification>x",
                json!({"promptSource":"system"}),
            ),
            from(
                "u4",
                "2026-10-01T10:03:00Z",
                "/compact",
                json!({"origin":{"kind":"human"}}),
            ),
            from(
                "u5",
                "2026-10-01T10:04:00Z",
                "typed, older Claude",
                json!({"entrypoint":"cli"}),
            ),
            from(
                "u6",
                "2026-10-01T10:05:00Z",
                "script, older Claude",
                json!({"entrypoint":"sdk-py"}),
            ),
            from(
                "u7",
                "2026-10-01T10:06:00Z",
                "<system-reminder>x",
                json!({}),
            ),
        ],
    )?;
    Ok(())
}

fn expected_authors() -> Vec<Authored> {
    [
        ("typed", "person"),
        ("from a script", "program"),
        ("<task-notification>x", "harness"),
        ("/compact", "person"),
        ("typed, older Claude", "person"),
        ("script, older Claude", "program"),
        ("<system-reminder>x", "harness"),
    ]
    .iter()
    .map(|(text, author)| (Some((*text).to_owned()), Some((*author).to_owned())))
    .collect()
}

#[test]
fn claude_says_who_wrote_each_prompt_and_when_the_turn_ended() -> TestResult {
    let world = world()?;
    write_mixed_prompts(&world)?;
    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(authors(&world)?, expected_authors());
    assert_eq!(
        turn_rows(&world)?[0].3.as_deref(),
        Some("2026-10-01T10:00:09Z")
    );
    assert_eq!(
        turn_rows(&world)?[1].3,
        None,
        "no end on record stays unknown"
    );
    Ok(())
}

#[test]
fn an_older_history_gains_authors_and_turn_ends_without_storing_text_again() -> TestResult {
    let world = world()?;
    write_mixed_prompts(&world)?;
    run(&world, &[Harness::ClaudeCode])?;
    // A history imported before this version: migration 9 walks it once more, and the
    // walk adds the two facts without storing any message, call or usage again.
    let database = world.dir.path().join("data/cutokyo.db");
    let connection = rusqlite::Connection::open(&database)?;
    let kinds = |connection: &rusqlite::Connection| -> rusqlite::Result<Vec<(String, i64)>> {
        connection
            .prepare(
                "SELECT kind, count(*) FROM raw_observations
                 WHERE kind<>'claude.history.session' GROUP BY 1 ORDER BY 1",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    };
    let mut complete = kinds(&connection)?;
    complete.retain(|(kind, _)| kind != "claude.history.message");
    connection.execute_batch(
        "PRAGMA foreign_keys=OFF;
         DELETE FROM raw_observations WHERE kind IN
             ('claude.history.message', 'claude.history.message_author', 'claude.history.turn');
         UPDATE turns SET ended_at=NULL, ended_at_epoch=NULL;
         ALTER TABLE messages DROP COLUMN author;
         ALTER TABLE sessions DROP COLUMN opened_in;
         PRAGMA user_version=8;",
    )?;
    let World {
        dir,
        roots,
        core,
        project,
    } = world;
    drop(core);
    let world = World {
        core: open_core(dir.path())?,
        dir,
        roots,
        project,
    };
    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(authors(&world)?, expected_authors());
    assert_eq!(
        turn_rows(&world)?[0].3.as_deref(),
        Some("2026-10-01T10:00:09Z")
    );
    assert_eq!(
        kinds(&connection)?,
        complete,
        "message texts are not stored again"
    );
    Ok(())
}

#[test]
fn claude_prompts_become_turns_and_subagent_transcripts_become_agent_runs() -> TestResult {
    let world = world()?;
    let cwd = world.project.clone();
    let parent = write_claude(
        &world,
        &[
            prompted(
                claude_user(&cwd, "u1", "2026-10-01T10:00:00Z", "first ask"),
                P1,
            ),
            claude_assistant(&cwd, "a1", "2026-10-01T10:00:05Z", "on it", Some("toolu_1")),
            prompted(
                claude_result(&cwd, "r1", "2026-10-01T10:00:06Z", "toolu_1"),
                P1,
            ),
            prompted(
                claude_user(&cwd, "u2", "2026-10-01T10:05:00Z", "second ask"),
                P2,
            ),
            claude_assistant(&cwd, "a2", "2026-10-01T10:05:03Z", "done", None),
        ],
    )?;
    let agents = parent.with_extension("").join("subagents");
    fs::create_dir_all(&agents)?;
    let transcript = agents.join("agent-a1b2.jsonl");
    fs::write(
        &transcript,
        jsonl(&[
            prompted(
                claude_user(&cwd, "s1", "2026-10-01T10:00:07Z", "subtask"),
                P1,
            ),
            claude_assistant(&cwd, "s2", "2026-10-01T10:00:30Z", "subtask done", None),
        ]),
    )?;
    fs::write(
        agents.join("agent-a1b2.meta.json"),
        json!({"agentType":"Explore","toolUseId":"toolu_1"}).to_string(),
    )?;
    settle(&transcript)?;

    run(&world, &[Harness::ClaudeCode])?;
    let turns = turn_rows(&world)?;
    assert_eq!(
        turns,
        vec![
            (Some(P1.into()), 0, "2026-10-01T10:00:00Z".into(), None),
            (Some(P2.into()), 1, "2026-10-01T10:05:00Z".into(), None),
        ],
        "a subagent's copy of the parent's promptId opens no turn"
    );
    let links = turn_links(&world)?;
    assert_eq!(
        links,
        vec![
            ("user".into(), Some(P1.into())),
            ("Bash".into(), Some(P1.into())),
            ("assistant".into(), Some(P1.into())),
            ("user".into(), Some(P2.into())),
            ("assistant".into(), Some(P2.into())),
        ]
    );

    let expected_id = format!(
        "agent:sha256:{}",
        crate::adapters::history::sha256_hex(b"a1b2")
    );
    assert_eq!(
        agent_run_rows(&world)?,
        vec![(
            expected_id,
            CLAUDE_ID.to_owned(),
            Some("Explore".to_owned()),
            "2026-10-01T10:00:07Z".to_owned(),
            Some("2026-10-01T10:00:30Z".to_owned()),
            "unknown".to_owned(),
        )],
        "Claude records no outcome for a subagent, so none is claimed"
    );

    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(turn_rows(&world)?.len(), 2, "a re-import changes nothing");
    assert_eq!(agent_run_rows(&world)?.len(), 1);
    Ok(())
}

#[test]
fn codex_tasks_become_turns_with_their_messages_and_calls() -> TestResult {
    let world = world()?;
    let mut lines = codex_lines(&world, "0.153.0");
    lines.insert(
        2,
        json!({"timestamp":"2026-10-01T10:00:01.500Z","ordinal":1,"type":"event_msg","payload":{
            "type":"task_started","turn_id":"turn-1","started_at":1_790_000_000_i64}}),
    );
    lines.push(
        json!({"timestamp":"2026-10-01T10:00:06.000Z","ordinal":8,"type":"event_msg","payload":{
        "type":"task_complete","turn_id":"turn-1","started_at":1_790_000_000_i64,
        "completed_at":1_790_000_009_i64,"last_agent_message":"The synthetic build uses cargo."}}),
    );
    write_codex(&world, &lines)?;

    run(&world, &[Harness::Codex])?;
    assert_eq!(
        turn_rows(&world)?,
        vec![(
            Some(crate::adapters::history::portable("turn-1")),
            0,
            "2026-09-21T14:13:20Z".into(),
            Some("2026-09-21T14:13:29Z".into()),
        )]
    );
    let turn_of_each = turn_links(&world)?;
    assert!(!turn_of_each.is_empty());
    assert!(
        turn_of_each
            .iter()
            .all(|(_, turn)| *turn == Some(crate::adapters::history::portable("turn-1"))),
        "every message and call names its turn: {turn_of_each:?}"
    );
    Ok(())
}

#[test]
fn codex_assistant_replies_in_the_current_rollout_format_are_messages() -> TestResult {
    let world = world()?;
    let mut lines = codex_lines(&world, "0.172.0");
    // Codex 0.172 tags assistant response items `unknown` and spells the block `Text`.
    lines[6] = codex_item(
        6,
        "2026-10-01T10:00:04.000Z",
        &json!({"type":"AgentMessage","id":"item-2","phase":"final_answer","content":[{"type":"Text","text":"The synthetic build uses cargo."}]}),
    );
    lines.push(json!({"timestamp":"2026-10-01T10:00:04.100Z","ordinal":8,"type":"response_item","payload":{"type":"message","id":"item-2","role":"assistant",
        "content":[{"type":"output_text","text":"The synthetic build uses cargo."}],"phase":"final_answer",
        "internal_chat_message_metadata_passthrough":{"turn_id":"turn-1","content_item_kinds":["unknown"]}}}));
    write_codex(&world, &lines)?;

    run(&world, &[Harness::Codex])?;
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let mut statement = connection.prepare("SELECT role, text FROM messages ORDER BY role")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        rows,
        vec![
            ("assistant".into(), "The synthetic build uses cargo.".into()),
            ("user".into(), "Explain the synthetic build".into()),
        ]
    );
    Ok(())
}

#[test]
fn codex_without_a_session_meta_header_is_unsupported_with_capped_raw_evidence() -> TestResult {
    let world = world()?;
    let lines = (0..50)
        .map(|i| json!({"type":"mystery","n":i}))
        .collect::<Vec<_>>();
    let path = world
        .roots
        .codex
        .join(format!("sessions/2026/10/01/rollout-x-{CODEX_ID}.jsonl"));
    fs::create_dir_all(path.parent().ok_or("parent")?)?;
    fs::write(&path, jsonl(&lines))?;
    let report = run(&world, &[Harness::Codex])?;
    assert_eq!(report.harnesses[0].unsupported, 1);
    assert!(all(&world)?.is_empty());
    let raw: i64 = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?
        .query_row("SELECT count(*) FROM raw_observations", [], |row| {
            row.get(0)
        })?;
    assert!(
        raw > 0 && raw <= 21,
        "raw evidence is preserved but capped: {raw}"
    );
    Ok(())
}

#[test]
fn live_capture_and_import_merge_instead_of_duplicating() -> TestResult {
    let world = world()?;
    let lines = claude_lines(&world);
    write_claude(&world, &lines)?;
    // Live capture stored the first user message under its native message ID earlier.
    let live = live_claude_message(&world.project)?;
    world.core.capture(&live)?;
    world.core.drain()?;
    run(&world, &[Harness::ClaudeCode])?;
    let sessions = all(&world)?;
    assert_eq!(
        sessions.len(),
        1,
        "live and imported evidence project one session"
    );
    let detail = world
        .core
        .session_detail(sessions[0].session_id.as_str())?
        .ok_or("detail")?;
    let users = detail
        .messages
        .iter()
        .filter(|m| m.text.as_deref() == Some("How do I list synthetic files?"))
        .count();
    assert_eq!(users, 1, "the same native message is one message");
    // The hook channel outranks local-state evidence for the session record.
    assert_eq!(
        sessions[0].provenance.channel,
        cutokyo_domain::CaptureChannel::HookOrPlugin
    );
    Ok(())
}

fn codex_prompt_count(import_first: bool) -> Result<usize, Box<dyn Error>> {
    let world = world()?;
    let path = write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    settle(&path)?;
    if import_first {
        run(&world, &[Harness::Codex])?;
    }
    // Codex's UserPromptSubmit names the session and turn but carries no prompt id.
    let payload = json!({
        "session_id": CODEX_ID, "turn_id": "turn-1", "hook_event_name": "UserPromptSubmit",
        "cwd": world.project, "model": "synthetic-codex", "prompt": "Explain the synthetic build",
    });
    Application::new().capture_native_hook(
        &runtime_paths(world.dir.path())?,
        Harness::Codex,
        "0.153.4",
        &serde_json::to_vec(&payload)?,
        cutokyo_domain::Timestamp::parse("2026-10-01T10:00:02Z")?,
    )?;
    world.core.drain()?;
    run(&world, &[Harness::Codex])?;
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 1, "hook and import project one session");
    let detail = world
        .core
        .session_detail(sessions[0].session_id.as_str())?
        .ok_or("detail")?;
    Ok(detail
        .messages
        .iter()
        .filter(|m| m.text.as_deref() == Some("Explain the synthetic build"))
        .count())
}

#[test]
fn live_codex_prompt_hook_and_import_merge_in_either_order() -> TestResult {
    assert_eq!(codex_prompt_count(false)?, 1, "hook first, then import");
    assert_eq!(codex_prompt_count(true)?, 1, "import first, then hook");
    Ok(())
}

#[test]
fn same_second_tool_calls_keep_transcript_order() -> TestResult {
    let world = world()?;
    let mut lines = codex_lines(&world, "0.153.4");
    // Every fixture item shares one start second; add commands after the first so
    // only capture order can tell them apart.
    for (ordinal, id) in [(8, "cmd-zz"), (9, "cmd-aa"), (10, "cmd-mm"), (11, "cmd-00")] {
        lines.push(codex_item(
            ordinal,
            "2026-10-01T10:00:06.000Z",
            &json!({"type":"CommandExecution","id":id,"command":["echo",id],"cwd":world.project,"status":"completed","exit_code":0,"aggregated_output":id}),
        ));
    }
    let path = write_codex(&world, &lines)?;
    settle(&path)?;
    run(&world, &[Harness::Codex])?;
    let sessions = all(&world)?;
    let detail = world
        .core
        .session_detail(sessions[0].session_id.as_str())?
        .ok_or("detail")?;
    let order: Vec<String> = detail
        .tool_calls
        .iter()
        .filter_map(|tool| tool.input.as_ref().map(ToString::to_string))
        .collect();
    let expected = ["synthetic", "cmd-zz", "cmd-aa", "cmd-mm", "cmd-00"];
    assert_eq!(order.len(), expected.len(), "{order:?}");
    for (got, want) in order.iter().zip(expected) {
        assert!(got.contains(want), "tool order {order:?}");
    }
    Ok(())
}

#[test]
fn deleted_sessions_stay_deleted_until_explicitly_restored() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    run(&world, &[])?;
    let sessions = all(&world)?;
    let claude = sessions
        .iter()
        .find(|s| s.harness == Harness::ClaudeCode)
        .ok_or("claude")?;
    world.core.delete_session(&claude.session_id)?;
    // The native file still exists and even grows; the deletion decision still holds.
    let mut file = OpenOptions::new().append(true).open(claude_file(&world))?;
    write!(
        file,
        "{}",
        jsonl(&[claude_user(
            &world.project,
            "u5",
            "2026-10-02T10:00:00Z",
            "Resurrection attempt"
        )])
    )?;
    drop(file);
    let report = run(&world, &[])?;
    assert_eq!(report.harnesses[0].skipped_deleted, 1);
    assert_eq!(all(&world)?.len(), 1, "only codex remains");
    assert!(find(&world, "Resurrection")?.is_empty());
    let report = run(&world, &[])?;
    assert_eq!(report.harnesses[0].skipped_deleted, 1);
    assert_eq!(all(&world)?.len(), 1);
    // Explicit restore brings it back.
    let restored = world.core.import_native_history(
        &world.roots,
        &HistoryImportOptions {
            restore_deleted: true,
            ..HistoryImportOptions::unbounded(vec![])
        },
    )?;
    assert_eq!(restored.restored_deleted, 1);
    assert_eq!(all(&world)?.len(), 2);
    assert_eq!(find(&world, "Resurrection")?.len(), 1);
    Ok(())
}

#[test]
fn retention_counts_from_the_last_use_of_a_session_not_its_first_import() -> TestResult {
    let world = world()?;
    // A hook saw the session first, so it outranks every later import of its record.
    world.core.capture(&live_claude_message(&world.project)?)?;
    world.core.drain()?;
    write_claude(&world, &claude_lines(&world))?;
    run(&world, &[Harness::ClaudeCode])?;
    let expired = |now: &str| -> Result<usize, Box<dyn Error>> {
        let plan = world
            .core
            .preview_retention(30, &cutokyo_domain::Timestamp::parse(now)?)?;
        Ok(plan.session_ids.len())
    };
    assert_eq!(expired("2026-12-02T00:00:00Z")?, 1, "unused for 60 days");

    let mut file = OpenOptions::new().append(true).open(claude_file(&world))?;
    write!(
        file,
        "{}",
        jsonl(&[claude_user(
            &world.project,
            "u9",
            "2026-12-01T10:00:00Z",
            "Back to the same session"
        )])
    )?;
    drop(file);
    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(expired("2026-12-02T00:00:00Z")?, 0, "used yesterday");
    assert_eq!(expired("2027-01-02T00:00:00Z")?, 1, "unused for 31 days");
    Ok(())
}

#[test]
fn delete_all_is_not_undone_by_the_next_startup_scan() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let db = opencode_db(&world, "1.18.28", false)?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "Opencode before delete-all",
        1_790_000_001_000,
    )?;
    drop(db);
    run(&world, &[])?;
    assert_eq!(all(&world)?.len(), 3);
    world
        .core
        .delete_all(crate::store::DELETE_ALL_CONFIRMATION)?;
    let report = run(&world, &[])?;
    assert!(all(&world)?.is_empty(), "{report:?}");
    // The deleted session stays deleted even if its file keeps growing, but a session
    // that starts after the deletion is genuinely new and is imported.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let mut file = OpenOptions::new().append(true).open(claude_file(&world))?;
    write!(
        file,
        "{}",
        jsonl(&[claude_user(
            &world.project,
            "u6",
            "2026-10-03T10:00:00Z",
            "Growth of a deleted session"
        )])
    )?;
    drop(file);
    let fresh = "01a00000-0000-7000-8000-000000000002";
    let path = world.roots.codex.join(format!(
        "sessions/2026/10/03/rollout-2026-10-03T10-00-00-{fresh}.jsonl"
    ));
    fs::create_dir_all(path.parent().ok_or("parent")?)?;
    let mut lines = codex_lines(&world, "0.153.4");
    lines[0] = codex_meta(&world, "0.153.4", fresh, fresh, &json!("cli"));
    fs::write(&path, jsonl(&lines))?;
    run(&world, &[])?;
    assert!(find(&world, "Growth of a deleted")?.is_empty());
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].native_resume_id.as_deref(), Some(fresh));
    Ok(())
}

#[test]
fn delete_all_covers_an_opencode_session_not_imported_yet() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.18.28", false)?;
    let add = |message: &str, part: &str, text: &str, at: i64| {
        opencode_add(&db, message, part, "user", text, at)
    };
    add("msg_1", "prt_1", "Before delete-all", 1_790_000_001_000)?;
    world
        .core
        .delete_all(crate::store::DELETE_ALL_CONFIRMATION)?;
    let report = run(&world, &[Harness::OpenCode])?;
    assert_eq!(report.harnesses[0].skipped_deleted, 1);
    assert!(all(&world)?.is_empty());
    // As with the other agents, it stays deleted even if the conversation goes on.
    add("msg_2", "prt_2", "After delete-all", 4_000_000_000_000)?;
    run(&world, &[Harness::OpenCode])?;
    assert!(all(&world)?.is_empty());
    Ok(())
}

#[test]
fn deleting_history_covers_events_still_waiting_to_be_stored() -> TestResult {
    let world = world()?;
    let mut event = live_claude_message(&world.project)?;
    world.core.capture(&event)?;
    world.core.drain()?;
    let mut wait = |id: &str| -> TestResult {
        event.observation_id = cutokyo_domain::ObservationId::parse(format!("obs:test:{id}"))?;
        event.source.native.event_id = Some(id.to_owned());
        event.payload["message_id"] = format!("message:{id}").into();
        event.payload["native_message_id"] = id.into();
        world.core.capture(&event)?;
        Ok(())
    };

    wait("before-session-delete")?;
    let session = all(&world)?.pop().ok_or("session")?.session_id;
    world.core.delete_session(&session)?;
    world.core.drain()?;
    assert!(all(&world)?.is_empty(), "one session");

    wait("before-delete-all")?;
    assert!(world.core.delete_all("wrong phrase").is_err());
    world
        .core
        .delete_all(crate::store::DELETE_ALL_CONFIRMATION)?;
    world.core.drain()?;
    assert!(all(&world)?.is_empty(), "all history");

    // The app stores a backlog in batches; the deletion can arrive between two of them.
    wait("first-of-backlog")?;
    wait("second-of-backlog")?;
    let mut deleted = None;
    world.core.drain_in_batches(usize::MAX, 1, || {
        deleted = Some(world.core.delete_all(crate::store::DELETE_ALL_CONFIRMATION));
    })?;
    deleted.ok_or("the backlog had one batch")??;
    assert!(all(&world)?.is_empty(), "during a backlog");
    Ok(())
}

#[test]
fn secrets_are_redacted_before_they_reach_the_store_or_search() -> TestResult {
    let world = world()?;
    let mut lines = claude_lines(&world);
    lines.push(claude_user(
        &world.project,
        "u7",
        "2026-10-01T10:09:00Z",
        &format!("my token is {} ok", synthetic_secret()),
    ));
    write_claude(&world, &lines)?;
    run(&world, &[Harness::ClaudeCode])?;
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    for (table, column) in [("raw_observations", "payload_json"), ("messages", "text")] {
        let leaked: i64 = connection.query_row(
            &format!("SELECT count(*) FROM {table} WHERE {column} LIKE '%R7mK2pQ9x%'"),
            [],
            |row| row.get(0),
        )?;
        assert_eq!(leaked, 0, "{table}.{column}");
    }
    assert!(find(&world, "B4nL6vT8wY1sH3jD5gF0c3c2qPK")?.is_empty());
    Ok(())
}

#[test]
fn bounded_runs_resume_where_they_stopped_and_report_pending() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let tiny = HistoryImportOptions {
        max_bytes: 1,
        max_duration: None,
        ..HistoryImportOptions::default()
    };
    let first = world.core.import_native_history(&world.roots, &tiny)?;
    assert!(!first.complete);
    assert!(first.harnesses.iter().map(|h| h.pending).sum::<u64>() >= 1);
    let mut guard = 0;
    loop {
        let report = world.core.import_native_history(&world.roots, &tiny)?;
        guard += 1;
        if report.complete || guard > 20 {
            break;
        }
    }
    assert_eq!(all(&world)?.len(), 2);
    let status = world.core.history_import_status()?;
    assert!(status.last_run.is_some() && !status.sources.is_empty());
    Ok(())
}

/// Listing a large history can outlast a whole slice. The app then used to stay on
/// "pending" forever, because no slice ever reached its first file.
#[test]
fn every_run_makes_progress_however_little_time_it_gets() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    write_codex(&world, &codex_lines(&world, "0.153.4"))?;
    let db = opencode_db(&world, "1.18.28", false)?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "Draft a synthetic opencode plan",
        1_790_000_001_000,
    )?;
    let no_time = HistoryImportOptions {
        max_duration: Some(std::time::Duration::ZERO),
        ..HistoryImportOptions::default()
    };
    let mut runs = 0;
    while !world
        .core
        .import_native_history(&world.roots, &no_time)?
        .complete
    {
        runs += 1;
        assert!(runs < 50, "the import never finishes");
    }
    assert_eq!(all(&world)?.len(), 3);
    Ok(())
}

#[test]
fn missing_history_locations_are_unavailable_not_errors() -> TestResult {
    let world = world()?;
    let report = run(&world, &[])?;
    assert!(report.complete);
    assert!(
        report
            .harnesses
            .iter()
            .all(|h| !h.available && h.discovered == 0)
    );
    Ok(())
}

#[test]
fn claude_usage_counts_each_message_once_from_its_final_block() -> TestResult {
    let world = world()?;
    let cwd = world.project.clone();
    // One API message written as three content-block records that each repeat `usage`;
    // the first two carry partial output counts, the last the final ones.
    let block = |uuid: &str, ts: &str, output: u64, kind: Value| {
        json!({"type":"assistant","uuid":uuid,"timestamp":ts,"cwd":cwd,"sessionId":CLAUDE_ID,"version":"2.1.0",
            "message":{"id":"msg_multi","model":"synthetic-model","role":"assistant","content":[kind],
            "usage":{"input_tokens":4,"output_tokens":output,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200}}})
    };
    let second = |uuid: &str| {
        json!({"type":"assistant","uuid":uuid,"timestamp":"2026-10-01T10:02:00Z","cwd":cwd,"sessionId":CLAUDE_ID,"version":"2.1.0",
            "message":{"id":"msg_second","model":"synthetic-model","role":"assistant","content":[{"type":"text","text":"second"}],
            "usage":{"input_tokens":1,"output_tokens":7,"cache_read_input_tokens":50,"cache_creation_input_tokens":0}}})
    };
    write_claude(
        &world,
        &[
            claude_user(&cwd, "u1", "2026-10-01T10:00:00Z", "multi block request"),
            block(
                "a1",
                "2026-10-01T10:01:00Z",
                2,
                json!({"type":"thinking","thinking":"x"}),
            ),
            block(
                "a2",
                "2026-10-01T10:01:01Z",
                2,
                json!({"type":"text","text":"answer"}),
            ),
            block(
                "a3",
                "2026-10-01T10:01:02Z",
                30,
                json!({"type":"tool_use","id":"toolu_m","name":"Bash","input":{}}),
            ),
            second("a4"),
        ],
    )?;
    // Fresh file: the newest message may still be growing, so only msg_multi counts.
    fs::OpenOptions::new()
        .write(true)
        .open(claude_file(&world))?
        .set_modified(std::time::SystemTime::now())?;
    run(&world, &[Harness::ClaudeCode])?;
    let sessions = all(&world)?;
    let usage = world.core.usage(&sessions[0].session_id)?;
    assert_eq!(
        usage.output_tokens,
        Some(30),
        "final block's 30, never 2+2+30"
    );
    assert_eq!(usage.input_tokens, Some(4 + 1000 + 200));
    // Once settled, the held-back message is counted exactly once, and nothing doubles.
    settle(&claude_file(&world))?;
    let report = run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(
        report.harnesses[0].scanned, 1,
        "a source holding usage is revisited"
    );
    let usage = world.core.usage(&sessions[0].session_id)?;
    assert_eq!(usage.output_tokens, Some(37), "30 + 7");
    assert_eq!(usage.cache_read_tokens, Some(1050));
    assert_eq!(usage.cache_write_tokens, Some(200));
    assert_eq!(usage.input_tokens, Some(4 + 1000 + 200 + 1 + 50));
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let keys: i64 = connection.query_row(
        "SELECT count(DISTINCT native_usage_key) FROM usage_values",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(keys, 2, "two messages are two usage keys");
    let again = run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(totals(&again).0, 0);
    assert_eq!(
        world.core.usage(&sessions[0].session_id)?.output_tokens,
        Some(37)
    );
    Ok(())
}

#[test]
fn opencode_input_includes_cache_with_breakdown() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.18.28", false)?;
    opencode_add(&db, "msg_1", "prt_1", "user", "question", 1_790_000_001_000)?;
    db.execute(
        "INSERT INTO part(id, message_id, session_id, time_created, time_updated, data) VALUES ('prt_s','msg_1',?1,1790000002000,1790000002000,?2)",
        rusqlite::params![OPENCODE_ID, json!({"type":"step-finish","tokens":{"input":30,"output":6,"cache":{"read":700,"write":0}},"cost":0}).to_string()],
    )?;
    drop(db);
    run(&world, &[Harness::OpenCode])?;
    let sessions = all(&world)?;
    let usage = world.core.usage(&sessions[0].session_id)?;
    assert_eq!(
        (
            usage.input_tokens,
            usage.cache_read_tokens,
            usage.output_tokens
        ),
        (Some(730), Some(700), Some(6))
    );
    Ok(())
}

#[test]
fn native_ids_survive_redaction_as_distinct_identities() -> TestResult {
    let world = world()?;
    let mut lines = claude_lines(&world);
    // Provider-prefixed IDs are scanner-shaped; they must not collapse to one marker.
    for index in 1..=3 {
        lines.push(claude_assistant(
            &world.project,
            &format!("x{index}"),
            "2026-10-01T10:08:00Z",
            &format!("distinct {index}"),
            Some(&format!("toolu_01ABCDEFGHJKLMNPQRSTUV{index:02}")),
        ));
    }
    write_claude(&world, &lines)?;
    run(&world, &[Harness::ClaudeCode])?;
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let marked: i64 = connection.query_row(
        "SELECT count(*) FROM raw_observations WHERE payload_json LIKE '%REDACTED_SECRET%'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(
        marked, 0,
        "identifiers are stored as digests, not scanner-shaped text"
    );
    let tools: i64 = connection.query_row(
        "SELECT count(DISTINCT tool_call_id) FROM tool_calls",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(tools, 4);
    Ok(())
}

/// The scanner takes these names for secrets. The same text as content stays redacted.
#[test]
fn harness_names_survive_redaction_and_content_does_not() -> TestResult {
    let guard = crate::redaction::Redactor::new()?;
    let name = "gemini-4-hydrogen-low";
    let payload = serde_json::json!({
        "session_id": "ses_1d0c5f0e8ffeQ2bJ7mK4pXw9Zt",
        "model": name,
        "usage": { "model": name },
        "tool_name": "mcp__vault__read",
        "project": "site",
        "native_payload": { "model": name, "tool_name": "Bash" },
        "text": format!("token {}", ["ghp_R7mK2pQ9x", "B4nL6vT8wY1sH3jD5gF0c3c2qPK"].concat()),
    });
    let kept = guard.redact_observation(&payload)?.value;
    for field in [
        "session_id",
        "model",
        "usage",
        "tool_name",
        "project",
        "native_payload",
    ] {
        assert_eq!(kept[field], payload[field], "{field}");
    }
    assert_eq!(kept["text"], "token [REDACTED_SECRET]");
    Ok(())
}

// --- Background refresh (`cutokyo mcp serve`) ---------------------------------------

fn runtime_paths(dir: &Path) -> Result<crate::config::RuntimePaths, Box<dyn Error>> {
    Ok(crate::config::RuntimePaths::discover(
        Some(dir.join("config/config.toml")),
        Some(dir.join("data")),
    )?)
}

#[test]
fn refresh_imports_new_history_without_a_desktop_and_releases_the_lock() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    let World {
        dir, roots, core, ..
    } = world;
    drop(core);
    let paths = runtime_paths(dir.path())?;
    let budget = std::time::Duration::from_secs(30);

    let first = Application::new().refresh_history(&paths, &roots, budget)?;
    let super::HistoryRefresh::Ran { complete, inserted } = first else {
        return Err(format!("expected a refresh pass, got {first:?}").into());
    };
    assert!(complete, "a small fixture finishes in one pass");
    assert!(inserted > 0, "the transcript was imported");

    // The lock is released after each pass: a desktop can open as the owner, and a
    // second pass reads nothing new.
    let again = Application::new().refresh_history(&paths, &roots, budget)?;
    assert_eq!(
        again,
        super::HistoryRefresh::Ran {
            complete: true,
            inserted: 0
        }
    );
    let owner = Application::new().open_local(
        &paths.database_file,
        &paths.spool_dir,
        crate::store::LockOwner::current("desktop-test", None)?,
    )?;
    let found = owner.import_native_history(&roots, &HistoryImportOptions::unbounded(vec![]))?;
    assert_eq!(totals(&found), (0, 0));
    Ok(())
}

#[test]
fn refresh_yields_to_a_core_that_owns_writes() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    let paths = runtime_paths(world.dir.path())?;

    let outcome = Application::new().refresh_history(
        &paths,
        &world.roots,
        std::time::Duration::from_secs(30),
    )?;

    assert_eq!(outcome, super::HistoryRefresh::WriterBusy);
    assert!(
        all(&world)?.is_empty(),
        "nothing was written behind the owner's back"
    );
    Ok(())
}

#[test]
fn doctor_warns_when_history_was_never_or_long_ago_imported() -> TestResult {
    let world = world()?;
    let database = world.dir.path().join("data/cutokyo.db");
    let queries = Application::new().open_read_only(&database)?;
    let never = super::history_freshness_check(&queries, 0);
    assert_eq!(never.status, super::DoctorCheckStatus::Warn);
    assert!(never.message.contains("never been imported"));

    write_claude(&world, &claude_lines(&world))?;
    run(&world, &[Harness::ClaudeCode])?;
    let report = queries
        .history_import_status()?
        .last_run
        .ok_or("import report")?;
    let finished = cutokyo_domain::Timestamp::parse(report.finished_at.as_str())?.unix_timestamp();

    let fresh = super::history_freshness_check(&queries, finished + 60);
    assert_eq!(fresh.status, super::DoctorCheckStatus::Pass);

    let two_days = 2 * 24 * 60 * 60;
    let stale = super::history_freshness_check(&queries, finished + two_days);
    assert_eq!(stale.status, super::DoctorCheckStatus::Warn);
    assert!(stale.message.contains("48 hours ago"), "{}", stale.message);
    Ok(())
}

#[test]
fn opencode_shell_commands_that_exit_non_zero_are_failed_calls() -> TestResult {
    let world = world()?;
    // 1.19 writes the same message and part rows as 1.18, so tool calls are projected.
    let db = opencode_db(&world, "1.19.6", false)?;
    opencode_add(&db, "msg_u", "prt_u", "user", "run it", 1_790_000_001_000)?;
    db.execute(
        "INSERT INTO message(id, session_id, time_created, time_updated, data) VALUES ('msg_a',?1,1790000002000,1790000002000,?2)",
        rusqlite::params![OPENCODE_ID, json!({"role":"assistant","modelID":"synthetic-model"}).to_string()],
    )?;
    // Both calls start in the same second; the one that worked started first.
    for (part, exit, start) in [
        ("prt_fail", 1, 1_790_000_002_500_i64),
        ("prt_ok", 0, 1_790_000_002_100),
    ] {
        let data = json!({"type":"tool","tool":"bash","callID":format!("call_{part}"),"state":{
            "status":"completed","input":{"command":"cat missing"},"output":"out",
            "metadata":{"exit":exit},"time":{"start":start,"end":1_790_000_003_000_i64}}});
        db.execute(
            "INSERT INTO part(id, message_id, session_id, time_created, time_updated, data) VALUES (?1,'msg_a',?2,1790000003000,1790000003000,?3)",
            rusqlite::params![part, OPENCODE_ID, data.to_string()],
        )?;
    }
    db.execute("UPDATE session SET time_updated=1790000004000", [])?;
    drop(db);

    run(&world, &[Harness::OpenCode])?;
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let mut statement =
        connection.prepare("SELECT started_at, state FROM tool_calls ORDER BY started_at")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        rows,
        [
            ("2026-09-21T14:13:22.1Z".into(), "succeeded".into()),
            ("2026-09-21T14:13:22.5Z".into(), "failed".into()),
        ]
    );
    Ok(())
}

/// A refused call is neither a success nor a mistake of the agent, and an `OpenCode`
/// failure keeps the text that says what went wrong.
#[test]
fn refused_calls_are_not_successes_or_agent_failures() -> TestResult {
    let world = world()?;
    let mut lines = codex_lines(&world, "0.153.4");
    lines.push(codex_item(
        8,
        "2026-10-01T10:00:06.000Z",
        &json!({"type":"CommandExecution","id":"cmd-no","command":["rm","x"],"cwd":world.project,"status":"declined","aggregated_output":"exec command rejected by user"}),
    ));
    settle(&write_codex(&world, &lines)?)?;
    let db = opencode_db(&world, "1.19.6", false)?;
    opencode_add(&db, "msg_u", "prt_u", "user", "run it", 1_790_000_001_000)?;
    db.execute(
        "INSERT INTO message(id, session_id, time_created, time_updated, data) VALUES ('msg_a',?1,1790000002000,1790000002000,?2)",
        rusqlite::params![OPENCODE_ID, json!({"role":"assistant","modelID":"synthetic-model"}).to_string()],
    )?;
    for (part, error) in [
        (
            "prt_no",
            "The user rejected permission to use this specific tool call.",
        ),
        (
            "prt_rule",
            "The user has specified a rule which prevents you from using this specific tool call. Here are some of the relevant rules []",
        ),
        (
            "prt_gone",
            "ENOENT: no such file or directory, open 'gone.rs'",
        ),
    ] {
        let data = json!({"type":"tool","tool":"read","callID":format!("call_{part}"),"state":{
            "status":"error","input":{"filePath":"gone.rs"},"error":error,
            "time":{"start":1_790_000_002_100_i64,"end":1_790_000_003_000_i64}}});
        db.execute(
            "INSERT INTO part(id, message_id, session_id, time_created, time_updated, data) VALUES (?1,'msg_a',?2,1790000003000,1790000003000,?3)",
            rusqlite::params![part, OPENCODE_ID, data.to_string()],
        )?;
    }
    db.execute("UPDATE session SET time_updated=1790000004000", [])?;
    drop(db);

    run(&world, &[Harness::Codex, Harness::OpenCode])?;
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let declined: String = connection.query_row(
        "SELECT state FROM tool_calls WHERE output_json LIKE '%rejected by user%'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(declined, "cancelled");
    let metrics = Application::new()
        .open_read_only(world.dir.path().join("data/cutokyo.db"))?
        .setup_metrics(&crate::store::MetricsWindow::default())?;
    let calls = |harness| {
        metrics
            .harnesses
            .iter()
            .find(|row| row.harness == harness)
            .map(|row| {
                (
                    row.finished_tool_calls,
                    row.failed_tool_calls,
                    row.blocked_tool_calls,
                )
            })
    };
    assert_eq!(calls(Harness::Codex), Some((1, 0, 0)));
    assert_eq!(calls(Harness::OpenCode), Some((3, 3, 2)));
    assert_eq!(
        metrics
            .failure_kinds
            .iter()
            .map(|row| (row.kind.as_str(), row.failures))
            .collect::<Vec<_>>(),
        [("missing_file", 1)]
    );
    Ok(())
}

#[test]
fn an_untitled_opencode_session_is_named_by_its_first_prompt() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.18.28", false)?;
    db.execute(
        "UPDATE session SET title = 'New session - 2026-12-10T06:32:35.975Z'",
        [],
    )?;
    opencode_add(
        &db,
        "msg_1",
        "prt_1",
        "user",
        "  Count the files  ",
        1_790_000_001_000,
    )?;
    opencode_add(
        &db,
        "msg_2",
        "prt_2",
        "user",
        "Now the folders",
        1_790_000_002_000,
    )?;
    drop(db);
    run(&world, &[])?;
    let sessions = all(&world)?;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].title.as_deref(), Some("Count the files"));
    Ok(())
}

#[test]
fn antigravity_conversations_import_prompts_replies_tools_usage_and_folders() -> TestResult {
    let world = world()?;
    agy_transcript(&world, AGY_ID, &agy_lines())?;
    agy_transcript(&world, AGY_SUBAGENT_ID, &agy_lines()[..1])?;
    agy_index(&world)?;
    let report = run(&world, &[Harness::Antigravity])?;
    assert!(report.complete);
    let sessions = all(&world)?;
    assert_eq!(
        sessions.len(),
        1,
        "subagent conversations stay out of the list"
    );
    let session = &sessions[0];
    assert_eq!(session.harness, Harness::Antigravity);
    assert_eq!(session.native_resume_id.as_deref(), Some(AGY_ID));
    assert_eq!(session.title.as_deref(), Some("List the agyfixture files"));
    assert_eq!(
        session.project_name.as_deref(),
        Some("synthetic-project"),
        "the folder comes from the conversation index"
    );
    let plan = world.core.resume_plan(session.session_id.as_str())?;
    assert_eq!(plan.executable, "agy");
    assert_eq!(plan.arguments, ["--conversation", AGY_ID]);
    assert_eq!(find(&world, "agyfixture")?.len(), 1);

    let detail = world
        .core
        .session_detail(session.session_id.as_str())?
        .ok_or("detail")?;
    let texts: Vec<_> = detail
        .messages
        .iter()
        .filter_map(|m| m.text.as_deref())
        .collect();
    assert_eq!(
        texts,
        ["List the agyfixture files", "Found agyfixture a.txt"]
    );
    let mut calls: Vec<_> = detail
        .tool_calls
        .iter()
        .map(|c| (c.native_tool_call_id.clone(), c.tool_name.clone(), c.state))
        .collect();
    calls.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        calls,
        [
            (Some("2".into()), "run_command".into(), RunState::Succeeded),
            (Some("3".into()), "run_command".into(), RunState::Failed),
        ]
    );
    let db = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let usage: Vec<(String, i64)> = db
        .prepare("SELECT metric, SUM(value) FROM usage_values GROUP BY metric ORDER BY metric")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    assert_eq!(
        usage,
        [
            ("cache_read_tokens".to_owned(), 900),
            ("input_tokens".to_owned(), 1050),
            ("output_tokens".to_owned(), 25),
        ],
        "input is fresh plus cache reads, with cache reads as its breakdown"
    );

    let again = run(&world, &[Harness::Antigravity])?;
    assert_eq!(
        totals(&again).0,
        0,
        "unchanged transcripts import nothing new"
    );
    Ok(())
}

/// Sessions with the app each was started in and whether a terminal can resume it.
type OpenedSession = (String, Option<OpenedIn>, bool);

fn opened(world: &World) -> Result<Vec<OpenedSession>, Box<dyn Error>> {
    let mut rows = all(world)?
        .into_iter()
        .map(|row| {
            (
                row.provenance.native.session_key,
                row.opened_in,
                row.native_resume_id.is_some(),
            )
        })
        .collect::<Vec<_>>();
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(rows)
}

#[test]
fn an_opencode_session_that_t3_code_prompted_says_so_and_still_resumes() -> TestResult {
    let world = world()?;
    let db = opencode_db(&world, "1.19.6", false)?;
    opencode_add(&db, "msg_1", "prt_1", "user", "first", 1_790_000_001_000)?;
    run(&world, &[])?;
    assert_eq!(opened(&world)?, [(OPENCODE_ID.to_owned(), None, true)]);

    opencode_add(&db, "msg_2", "prt_2", "user", "second", 1_790_000_002_000)?;
    db.execute(
        "UPDATE message SET data = json_set(data, '$.system', ?1) WHERE id = 'msg_2'",
        ["\n\n## T3 Code orchestration\n\nOrdinary coding tasks need no T3 tools."],
    )?;
    run(&world, &[])?;
    assert_eq!(
        opened(&world)?,
        [(OPENCODE_ID.to_owned(), Some(OpenedIn::T3Code), true)]
    );
    Ok(())
}

/// Removes the evidence of who wrote each prompt and of each session's facts, for a test
/// that puts back what an earlier version stored.
fn forget_authors_and_sessions(connection: &rusqlite::Connection) -> TestResult {
    connection.execute_batch(
        "PRAGMA foreign_keys=OFF;
         DELETE FROM raw_observations WHERE kind LIKE '%.history.message_author'
             OR kind LIKE '%.history.session';",
    )?;
    // No earlier version pointed at a record it did not have: drop what pointed at the deleted ones.
    let pointing: Vec<String> = connection
        .prepare(
            "SELECT DISTINCT m.name FROM sqlite_master m, pragma_table_info(m.name) c
             WHERE m.type = 'table' AND c.name = 'winning_observation_id'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for table in pointing
        .iter()
        .map(String::as_str)
        .chain(["projection_sources"])
    {
        let column = if table == "projection_sources" {
            "observation_id"
        } else {
            "winning_observation_id"
        };
        connection.execute(
            &format!(
                "DELETE FROM {table} WHERE {column} NOT IN (SELECT observation_id FROM raw_observations)"
            ),
            [],
        )?;
    }
    Ok(())
}

/// One Claude transcript as T3 Code's SDK session writes it.
fn t3_code_lines(world: &World) -> Vec<Value> {
    [
        ("u1", "2026-10-01T10:00:00Z", "typed in the app", "sdk"),
        (
            "u2",
            "2026-10-01T10:01:00Z",
            "[T3 Code: scheduled task \"t1\" sent this prompt, not the user typing in this chat.]\n\ngo",
            "sdk",
        ),
        (
            "u3",
            "2026-10-01T10:02:00Z",
            "<task-notification>done</task-notification>",
            "system",
        ),
    ]
    .into_iter()
    .map(|(id, at, text, source)| {
        let mut line = claude_user(&world.project, id, at, text);
        line["entrypoint"] = json!("t3-code");
        line["promptSource"] = json!(source);
        line
    })
    .collect()
}

#[test]
fn what_a_person_types_in_t3_code_is_theirs_and_the_session_says_where_it_was_opened() -> TestResult
{
    let world = world()?;
    write_claude(&world, &t3_code_lines(&world))?;
    let mut codex = codex_lines(&world, "0.170.0");
    codex[0]["payload"]["originator"] = json!("T3 Code");
    codex[0]["payload"]["source"] = json!("vscode");
    write_codex(&world, &codex)?;
    run(&world, &[Harness::ClaudeCode, Harness::Codex])?;
    let in_t3_code = |world: &World| -> TestResult {
        let rows = opened(world)?;
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|(_, app, resumable)| *app == Some(OpenedIn::T3Code) && *resumable),
            "{rows:?}"
        );
        Ok(())
    };
    in_t3_code(&world)?;
    let labels = |world: &World| -> Result<Vec<String>, Box<dyn Error>> {
        Ok(authors(world)?
            .into_iter()
            .map(|(_, author)| author.unwrap_or_default())
            .collect())
    };
    let expected = ["person", "person", "program", "harness"];
    assert_eq!(labels(&world)?, expected);

    // Filters keep the apps apart.
    let count = |app| -> Result<usize, Box<dyn Error>> {
        Ok(world
            .core
            .search(&SearchQuery {
                opened_in: Some(app),
                ..SearchQuery::default()
            })?
            .len())
    };
    assert_eq!(
        (count(OpenedIn::T3Code)?, count(OpenedIn::Terminal)?),
        (2, 0)
    );

    // Schema 9 called the typed prompt a program's. The upgrade reads the transcripts
    // again, corrects it, learns the app, and stores no message twice.
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let messages = |connection: &rusqlite::Connection| -> rusqlite::Result<i64> {
        connection.query_row(
            "SELECT count(*) FROM raw_observations WHERE kind LIKE '%.history.message'",
            [],
            |row| row.get(0),
        )
    };
    let before = messages(&connection)?;
    forget_authors_and_sessions(&connection)?;
    connection.execute_batch(
        "UPDATE messages SET author='program' WHERE author='person';
         ALTER TABLE sessions DROP COLUMN opened_in;
         PRAGMA user_version=9;",
    )?;
    let World {
        dir,
        roots,
        core,
        project,
    } = world;
    drop(core);
    let world = World {
        core: open_core(dir.path())?,
        dir,
        roots,
        project,
    };
    run(&world, &[Harness::ClaudeCode, Harness::Codex])?;
    assert_eq!(labels(&world)?, expected);
    in_t3_code(&world)?;
    assert_eq!(messages(&connection)?, before);
    Ok(())
}

/// One transcript as the Claude desktop app writes it, and who wrote each prompt. The app
/// drives Claude through the SDK and says `human` only for what the person sent.
fn claude_desktop_lines(world: &World) -> (Vec<Value>, Vec<Authored>) {
    let prompts = [
        ("typed in the app", "sdk", Some("human"), "person"),
        ("sent by the app itself", "sdk", None, "program"),
        (
            "<task-notification>done</task-notification>",
            "system",
            Some("task-notification"),
            "harness",
        ),
        ("from another session", "system", Some("peer"), "harness"),
    ];
    let lines = prompts
        .iter()
        .enumerate()
        .map(|(index, (text, source, origin, _))| {
            let at = format!("2026-10-01T10:0{index}:00Z");
            let mut line = claude_user(&world.project, &format!("u{index}"), &at, text);
            line["entrypoint"] = json!("claude-desktop");
            line["promptSource"] = json!(source);
            if let Some(kind) = origin {
                line["origin"] = json!({ "kind": kind });
            }
            line
        })
        .collect();
    let authors = prompts
        .iter()
        .map(|(text, _, _, author)| (Some((*text).to_owned()), Some((*author).to_owned())))
        .collect();
    (lines, authors)
}

#[test]
fn what_a_person_types_in_the_claude_desktop_app_is_theirs() -> TestResult {
    let world = world()?;
    let (lines, expected) = claude_desktop_lines(&world);
    write_claude(&world, &lines)?;
    run(&world, &[Harness::ClaudeCode])?;
    let desktop = [(CLAUDE_ID.to_owned(), Some(OpenedIn::ClaudeDesktop), true)];
    assert_eq!(authors(&world)?, expected);
    assert_eq!(opened(&world)?, desktop);

    // Schema 10 called the typed prompt a program's and did not know the app. The upgrade
    // reads the transcript again, corrects both, and stores no message twice.
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let messages = |connection: &rusqlite::Connection| -> rusqlite::Result<i64> {
        connection.query_row(
            "SELECT count(*) FROM raw_observations WHERE kind='claude.history.message'",
            [],
            |row| row.get(0),
        )
    };
    let before = messages(&connection)?;
    forget_authors_and_sessions(&connection)?;
    connection.execute_batch(
        "UPDATE messages SET author='program' WHERE author='person';
         UPDATE sessions SET opened_in=NULL;
         PRAGMA user_version=10;",
    )?;
    let World {
        dir,
        roots,
        core,
        project,
    } = world;
    drop(core);
    let world = World {
        core: open_core(dir.path())?,
        dir,
        roots,
        project,
    };
    run(&world, &[Harness::ClaudeCode])?;
    assert_eq!(authors(&world)?, expected);
    assert_eq!(opened(&world)?, desktop);
    assert_eq!(messages(&connection)?, before);
    Ok(())
}

#[test]
fn the_schema_11_reread_keeps_an_unfinished_one_and_skips_what_has_nothing_to_learn() -> TestResult
{
    let world = world()?;
    let connection = rusqlite::Connection::open(world.dir.path().join("data/cutokyo.db"))?;
    let sources = [
        (
            "done",
            "claude_code",
            90,
            json!({"usage_pending": {"m1": 1}}),
        ),
        (
            "walking",
            "claude_code",
            40,
            json!({"reread_until": 90, "reread_held": {"m2": 2}, "usage_pending": {"m3": 3}}),
        ),
        ("copy", "claude_code", 90, json!({"usage_owner": "another"})),
        ("s/agent:a", "claude_code", 90, json!({})),
        ("other", "codex", 90, json!({})),
    ];
    for (key, harness, offset, meta) in &sources {
        connection.execute(
            "INSERT INTO history_import_sources
                 (source_key, harness, format, status, size_bytes, stamp, byte_offset,
                  coverage_state, meta_json, updated_at_epoch)
             VALUES (?1, ?2, 'jsonl', 'imported', 90, 1, ?3, 'complete', ?4, 1)",
            rusqlite::params![key, harness, offset, meta.to_string()],
        )?;
    }
    connection.pragma_update(None, "user_version", 10)?;
    let World { dir, core, .. } = world;
    drop(core);
    drop(open_core(dir.path())?);

    let reread = |until: u64, held: Value| json!({"reread_until": until, "reread_held": held});
    for (key, offset, meta) in [
        ("done", 0, reread(90, json!({"m1": 1}))),
        ("walking", 0, reread(90, json!({"m2": 2}))),
        ("copy", 90, sources[2].3.clone()),
        ("s/agent:a", 90, json!({})),
        ("other", 90, json!({})),
    ] {
        let (found, stored): (i64, String) = connection.query_row(
            "SELECT byte_offset, meta_json FROM history_import_sources WHERE source_key=?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(
            (found, serde_json::from_str::<Value>(&stored)?),
            (offset, meta),
            "{key}"
        );
    }
    Ok(())
}

#[test]
fn sessions_in_t3_codes_own_folders_are_imported_but_not_offered_to_a_terminal() -> TestResult {
    let mut world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    let extra = world.dir.path().join("claude-work");
    world.roots.t3_code.claude = vec![extra.clone()];

    // The same transcript in both folders stays the agent's own, so it can be resumed.
    let shared = extra.join("projects/-synthetic-project");
    fs::create_dir_all(&shared)?;
    fs::copy(
        claude_file(&world),
        shared.join(format!("{CLAUDE_ID}.jsonl")),
    )?;
    let only = "22222222-2222-4222-8222-222222222222";
    let mut lines = t3_code_lines(&world);
    for line in &mut lines {
        line["sessionId"] = json!(only);
    }
    fs::write(shared.join(format!("{only}.jsonl")), jsonl(&lines))?;

    // Antigravity: one conversation in its own folder, one in a T3 Code profile.
    agy_transcript(&world, AGY_ID, &agy_lines())?;
    let profile = world.dir.path().join("t3/antigravity-acp");
    let own = std::mem::replace(&mut world.roots.antigravity, profile.clone());
    let conversation = "33333333-3333-4333-8333-333333333333";
    agy_transcript(&world, conversation, &agy_lines())?;
    world.roots.antigravity = own;
    world.roots.t3_code.antigravity = vec![profile];

    run(&world, &[Harness::ClaudeCode, Harness::Antigravity])?;
    let rows = opened(&world)?;
    let of = |key: &str| {
        rows.iter()
            .find(|row| row.0 == key)
            .map(|row| (row.1, row.2))
    };
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!(of(only), Some((Some(OpenedIn::T3Code), false)));
    assert_eq!(of(conversation), Some((Some(OpenedIn::T3Code), false)));
    assert_eq!(of(CLAUDE_ID), Some((None, true)));
    assert_eq!(of(AGY_ID), Some((Some(OpenedIn::Terminal), true)));

    let session = all(&world)?
        .into_iter()
        .find(|row| row.provenance.native.session_key == conversation)
        .ok_or("session")?;
    let refused = world.core.resume_plan(session.session_id.as_str());
    assert!(
        refused.is_err_and(|error| error.message.contains("open it in T3 Code")),
        "the reason names where it can be continued"
    );
    Ok(())
}

/// The sessions a filter finds, as `sessions list` would ask for them.
fn filtered(
    world: &World,
    project: Option<&str>,
    branch: Option<&str>,
) -> Result<usize, Box<dyn Error>> {
    Ok(world
        .core
        .search_page(&SearchQuery {
            project: project.map(str::to_owned),
            branch: branch.map(str::to_owned),
            ..SearchQuery::default()
        })?
        .sessions
        .len())
}

#[test]
fn a_branch_filter_finds_every_branch_a_claude_session_worked_on() -> TestResult {
    let world = world()?;
    let mut later = claude_user(&world.project, "u2", "2026-10-01T11:00:00Z", "carry on");
    later["gitBranch"] = json!("synthetic-second-branch");
    let mut lines = claude_lines(&world);
    lines.push(later);
    write_claude(&world, &lines)?;
    run(&world, &[Harness::ClaudeCode])?;

    assert_eq!(filtered(&world, None, Some("synthetic-branch"))?, 1);
    assert_eq!(filtered(&world, None, Some("synthetic-second-branch"))?, 1);
    let sessions = all(&world)?;
    assert_eq!(sessions[0].branch.as_deref(), Some("synthetic-branch"));
    Ok(())
}

#[test]
fn a_branch_filter_finds_a_codex_session_by_the_branch_in_its_header() -> TestResult {
    let world = world()?;
    let mut lines = codex_lines(&world, "0.153.0");
    lines[0]["payload"]["git"] = json!({"branch": "synthetic-codex-branch"});
    write_codex(&world, &lines)?;
    run(&world, &[Harness::Codex])?;

    assert_eq!(filtered(&world, None, Some("synthetic-codex-branch"))?, 1);
    let sessions = all(&world)?;
    assert_eq!(
        sessions[0].branch.as_deref(),
        Some("synthetic-codex-branch")
    );
    Ok(())
}

#[test]
fn a_project_folder_is_found_with_a_trailing_separator() -> TestResult {
    let world = world()?;
    write_claude(&world, &claude_lines(&world))?;
    run(&world, &[Harness::ClaudeCode])?;

    let folder = world.project.to_string_lossy().into_owned();
    for spelled in [format!("{folder}/"), "synthetic-project/".to_owned()] {
        assert_eq!(filtered(&world, Some(&spelled), None)?, 1, "{spelled}");
    }
    assert_eq!(filtered(&world, Some("/"), None)?, 0);
    Ok(())
}

// --- Recorded subagent sessions --------------------------------------------------------
//
// Real sessions in which the agent started one subagent, sanitized: `fixtures/harness`.

const AGY_RECORDED: &str = "00000000-0000-4000-8000-0000000000a1";
const AGY_RECORDED_SUBAGENT: &str = "00000000-0000-4000-8000-0000000000a2";

/// Input, output and cache-read tokens.
type Tokens = [Option<u64>; 3];

// 15,474 + 12,341 in, 61 + 29 out, 14,848 + 5,888 read from cache.
const OPENCODE_RECORDED_USAGE: Tokens = [Some(27_815), Some(90), Some(20_736)];
// 37,408 + 16,414 in, 455 + 357 out, 20,302 + 6,453 read from cache.
const AGY_RECORDED_USAGE: Tokens = [Some(53_822), Some(812), Some(26_755)];

macro_rules! recorded {
    ($path:literal) => {
        include_str!(concat!("../../../fixtures/harness/", $path))
    };
}

fn rows(text: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

fn recorded_opencode(world: &World) -> TestResult {
    let db = opencode_db(world, "1.19.6", false)?;
    db.execute("DELETE FROM session", [])?;
    for row in rows(recorded!(
        "opencode/v1.19.6/observed-sanitized/subagent-database.jsonl"
    ))? {
        let table = row["table"].as_str().ok_or("table")?;
        let columns: Vec<_> = row
            .as_object()
            .ok_or("row")?
            .iter()
            .filter(|(name, _)| *name != "table")
            .collect();
        let names: Vec<_> = columns.iter().map(|(name, _)| name.as_str()).collect();
        let values = columns.iter().map(|(_, value)| match value {
            Value::Null => rusqlite::types::Value::Null,
            Value::Number(number) => number.as_i64().unwrap_or_default().into(),
            Value::String(text) => text.clone().into(),
            data => data.to_string().into(),
        });
        db.execute(
            &format!(
                "INSERT INTO {table}({}) VALUES ({})",
                names.join(","),
                vec!["?"; names.len()].join(",")
            ),
            rusqlite::params_from_iter(values),
        )?;
    }
    Ok(())
}

fn recorded_antigravity(world: &World) -> TestResult {
    agy_transcript(
        world,
        AGY_RECORDED,
        &rows(recorded!(
            "antigravity/v1.6.4/observed-sanitized/transcript-session.jsonl"
        ))?,
    )?;
    agy_transcript(
        world,
        AGY_RECORDED_SUBAGENT,
        &rows(recorded!(
            "antigravity/v1.6.4/observed-sanitized/transcript-subagent.jsonl"
        ))?,
    )?;
    agy_index(world)?;
    let db = rusqlite::Connection::open(world.roots.antigravity.join("conversation_summaries.db"))?;
    db.execute("DELETE FROM conversation_summaries", [])?;
    for row in rows(recorded!(
        "antigravity/v1.6.4/observed-sanitized/conversation-index.jsonl"
    ))? {
        db.execute(
            "INSERT INTO conversation_summaries (conversation_id, title, workspace_uris, parent_conversation_id) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                row["conversation_id"].as_str(),
                row["title"].as_str(),
                row["workspace_uris"].as_str(),
                row["parent_conversation_id"].as_str()
            ],
        )?;
    }
    Ok(())
}

fn recorded_codex(world: &World) -> TestResult {
    let folder = world.roots.codex.join("sessions/2026/12/25");
    fs::create_dir_all(&folder)?;
    for text in [
        recorded!("codex/v0.180.0/observed-sanitized/rollout-session.jsonl"),
        recorded!("codex/v0.180.0/observed-sanitized/rollout-subagent.jsonl"),
    ] {
        let id = rows(text)?[0]["payload"]["id"]
            .as_str()
            .ok_or("thread")?
            .to_owned();
        let path = folder.join(format!("rollout-2026-12-25T11-13-30-{id}.jsonl"));
        fs::write(&path, text)?;
        settle(&path)?;
    }
    Ok(())
}

/// Delivers recorded events to live capture, in the order the agent sent them.
fn deliver(world: &World, harness: Harness, version: &str, events: &str) -> TestResult {
    for (index, event) in rows(events)?.iter().enumerate() {
        Application::new().capture_native_hook(
            &runtime_paths(world.dir.path())?,
            harness,
            version,
            &serde_json::to_vec(event)?,
            cutokyo_domain::Timestamp::parse(format!("2026-12-25T11:15:{index:02}Z"))?,
        )?;
    }
    Ok(())
}

/// The only session listed, with its tokens.
fn only_session(world: &World) -> Result<(SessionId, Tokens), Box<dyn Error>> {
    let sessions = all(world)?;
    let titles: Vec<_> = sessions.iter().map(|session| &session.title).collect();
    assert_eq!(sessions.len(), 1, "a subagent is not a session: {titles:?}");
    let id = sessions[0].session_id.clone();
    let usage = world.core.usage(&id)?;
    Ok((
        id,
        [
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_tokens,
        ],
    ))
}

/// Usage counts once however often it is read, survives a rebuild, and a deleted session
/// does not come back through its subagent.
fn imports_once_and_stays_deleted(world: &World, harness: Harness, expected: Tokens) -> TestResult {
    assert!(run(world, &[harness])?.complete);
    assert_eq!(only_session(world)?.1, expected);
    assert_eq!(totals(&run(world, &[harness])?).0, 0, "nothing new to read");
    let database = world.dir.path().join("data/cutokyo.db");
    crate::store::rebuild_projections(&mut rusqlite::Connection::open(database)?)?;
    let (id, usage) = only_session(world)?;
    assert_eq!(usage, expected);
    world.core.delete_session(&id)?;
    run(world, &[harness])?;
    assert!(all(world)?.is_empty(), "the subagent revived its session");
    Ok(())
}

#[test]
fn recorded_codex_subagent_counts_in_the_session_that_started_it() -> TestResult {
    let world = world()?;
    recorded_codex(&world)?;
    // 33,857 + 25,730 in, 120 + 94 out.
    imports_once_and_stays_deleted(
        &world,
        Harness::Codex,
        [Some(59_587), Some(214), Some(54_018)],
    )
}

#[test]
fn recorded_opencode_subagent_counts_in_the_session_that_started_it() -> TestResult {
    let world = world()?;
    recorded_opencode(&world)?;
    imports_once_and_stays_deleted(&world, Harness::OpenCode, OPENCODE_RECORDED_USAGE)
}

#[test]
fn recorded_opencode_subagent_is_not_a_session_while_it_runs() -> TestResult {
    let events = recorded!("opencode/v1.19.6/observed-sanitized/subagent-plugin-events.jsonl");
    let live = world()?;
    deliver(&live, Harness::OpenCode, "1.19.6", events)?;
    // One event at a time: what a later pass knows comes from the database.
    while live.core.drain_batch(1)?.inserted > 0 {}
    only_session(&live)?;
    recorded_opencode(&live)?;
    imports_once_and_stays_deleted(&live, Harness::OpenCode, OPENCODE_RECORDED_USAGE)
}

#[test]
fn recorded_antigravity_subagent_counts_in_the_conversation_that_started_it() -> TestResult {
    let world = world()?;
    recorded_antigravity(&world)?;
    imports_once_and_stays_deleted(&world, Harness::Antigravity, AGY_RECORDED_USAGE)
}

#[test]
fn recorded_antigravity_subagent_is_not_a_session_while_it_runs() -> TestResult {
    let events = recorded!("antigravity/v1.6.4/observed-sanitized/subagent-hooks.jsonl");
    let live = world()?;
    deliver(&live, Harness::Antigravity, "1.6.4", events)?;
    live.core.drain()?;
    only_session(&live)?;
    recorded_antigravity(&live)?;
    imports_once_and_stays_deleted(&live, Harness::Antigravity, AGY_RECORDED_USAGE)
}

#[test]
fn a_subagent_started_by_a_subagent_counts_in_the_top_session() -> TestResult {
    let world = world()?;
    recorded_opencode(&world)?;
    run(&world, &[Harness::OpenCode])?;
    let (_, [before, ..]) = only_session(&world)?;
    let db = rusqlite::Connection::open(world.roots.opencode.join("opencode.db"))?;
    db.execute_batch(
        r#"INSERT INTO session SELECT 'ses_NESTED', project_id, id, directory, 'nested', version, time_created, time_updated FROM session WHERE parent_id IS NOT NULL;
           INSERT INTO session SELECT 'ses_ORPHAN', project_id, 'ses_GONE', directory, 'orphan', version, time_created, time_updated FROM session WHERE id='ses_NESTED';
           INSERT INTO message SELECT 'msg_' || s.id, s.id, m.time_created, m.time_updated, m.data FROM session s, (SELECT * FROM message WHERE json_extract(data, '$.role')='assistant' LIMIT 1) m WHERE s.id IN ('ses_NESTED', 'ses_ORPHAN');
           INSERT INTO part SELECT 'prt_' || s.id, 'msg_' || s.id, s.id, 1798196970000, 1798196970000, '{"type":"step-finish","tokens":{"input":1000,"output":1,"reasoning":0,"cache":{"read":0,"write":0}}}' FROM session s WHERE s.id IN ('ses_NESTED', 'ses_ORPHAN');"#,
    )?;
    drop(db);
    let report = run(&world, &[Harness::OpenCode])?;
    assert_eq!(report.harnesses[0].skipped_subagent, 3);
    let (_, [after, ..]) = only_session(&world)?;
    assert_eq!(after, before.map(|tokens| tokens + 1000));
    Ok(())
}

#[test]
fn a_subagent_marked_by_an_earlier_version_is_read_once() -> TestResult {
    let earlier = world()?;
    recorded_opencode(&earlier)?;
    let path = earlier.roots.opencode.join("opencode.db");
    let db = rusqlite::Connection::open(&path)?;
    // The marker an earlier version left for the same unchanged subagent session.
    let (child, updated): (String, i64) = db.query_row(
        "SELECT id, time_updated FROM session WHERE parent_id IS NOT NULL",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    drop(db);
    rusqlite::Connection::open(earlier.dir.path().join("data/cutokyo.db"))?.execute(
        "INSERT INTO history_import_sources(source_key, harness, native_session_key, format, status, size_bytes, stamp, byte_offset, coverage_state, updated_at_epoch) VALUES ('opencode:' || ?1, 'opencode', ?1, 'opencode-sqlite', 'skipped_subagent', 11, ?2, 0, 'unavailable', 1)",
        rusqlite::params![child, updated],
    )?;
    run(&earlier, &[Harness::OpenCode])?;
    assert_eq!(only_session(&earlier)?.1, OPENCODE_RECORDED_USAGE);
    assert_eq!(totals(&run(&earlier, &[Harness::OpenCode])?).0, 0);
    Ok(())
}
