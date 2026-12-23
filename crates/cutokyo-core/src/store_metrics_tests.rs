//! Synthetic sessions with known interrupts, corrections, spans, cache use and failures.
use super::*;
use crate::store::{LockOwner, WriterStore};
use cutokyo_domain::{
    CaptureChannel, Confidence, Coverage, CoverageState, NativeIdentity, ObservationId,
    RawObservation, SourceProvenance,
};
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn observe(
    store: &WriterStore,
    id: &str,
    harness: Harness,
    kind: &str,
    at: &str,
    payload: Value,
) -> TestResult {
    let observation = RawObservation {
        observation_id: ObservationId::parse(format!("observation:{id}"))?,
        harness,
        observed_at: Timestamp::parse(at)?,
        kind: kind.to_owned(),
        source: SourceProvenance {
            channel: CaptureChannel::HookOrPlugin,
            captured_at: Timestamp::parse(at)?,
            native: NativeIdentity {
                event_id: Some(id.to_owned()),
                resume_id: None,
                session_key: payload["session_id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                sequence: None,
            },
            parser_version: "metrics-test-1".to_owned(),
            confidence: Confidence::Observed,
            coverage: Coverage {
                state: CoverageState::Complete,
                scope: "synthetic metrics".to_owned(),
                gaps: vec![],
            },
        },
        payload,
    };
    store.ingest_observation(&format!("{id}.jsonl"), &observation)?;
    Ok(())
}

fn message(
    store: &WriterStore,
    id: &str,
    harness: Harness,
    session: &str,
    role: &str,
    text: &str,
    at: &str,
) -> TestResult {
    observe(
        store,
        id,
        harness,
        "message",
        at,
        json!({
            "session_id": session,
            "message_id": format!("message:{id}"),
            "role": role,
            "text": text,
            "message_created_at": at,
        }),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "one synthetic call per line reads best"
)]
fn tool(
    store: &WriterStore,
    id: &str,
    harness: Harness,
    session: &str,
    name: &str,
    state: &str,
    input: &Value,
    at: &str,
) -> TestResult {
    observe(
        store,
        id,
        harness,
        "tool",
        at,
        json!({
            "session_id": session,
            "tool_name": name,
            "tool_call_id": format!("tool:{id}"),
            "tool_state": state,
            "tool_started_at": at,
            "tool_input": input.clone(),
        }),
    )
}

fn usage(store: &WriterStore, id: &str, session: &str, usage: &Value, at: &str) -> TestResult {
    observe(
        store,
        id,
        Harness::ClaudeCode,
        "usage",
        at,
        json!({"session_id": session, "project": "alpha", "usage": usage.clone()}),
    )
}

fn world() -> std::result::Result<(tempfile::TempDir, WriterStore), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    claude_session(&store)?;
    codex_sessions(&store)?;
    old_session(&store)?;
    Ok((root, store))
}

/// One October Claude session: interrupt, correction, compaction, repeat failures, cache.
fn claude_session(store: &WriterStore) -> TestResult {
    let claude = Harness::ClaudeCode;
    let a = "session:a";
    observe(
        store,
        "a0",
        claude,
        "session",
        "2026-10-10T09:59:00Z",
        json!({"session_id": a, "project": "alpha", "title": "a"}),
    )?;
    message(
        store,
        "a1",
        claude,
        a,
        "user",
        "fix the bug",
        "2026-10-10T10:00:00Z",
    )?;
    message(
        store,
        "a2",
        claude,
        a,
        "assistant",
        "on it",
        "2026-10-10T10:00:30Z",
    )?;
    message(
        store,
        "a3",
        claude,
        a,
        "assistant",
        "done",
        "2026-10-10T10:05:00Z",
    )?;
    message(
        store,
        "a4",
        claude,
        a,
        "user",
        "[Request interrupted by user]",
        "2026-10-10T10:05:10Z",
    )?;
    message(
        store,
        "a5",
        claude,
        a,
        "user",
        "No, use the other file",
        "2026-10-10T10:06:00Z",
    )?;
    message(
        store,
        "a6",
        claude,
        a,
        "assistant",
        "switching",
        "2026-10-10T10:06:20Z",
    )?;
    message(
        store,
        "a7",
        claude,
        a,
        "user",
        "<task-notification>done</task-notification>",
        "2026-10-10T10:07:00Z",
    )?;
    message(
        store,
        "a8",
        claude,
        a,
        "assistant",
        "finished",
        "2026-10-10T10:08:00Z",
    )?;
    message(
        store,
        "a9",
        claude,
        a,
        "user",
        "This session is being continued from a previous conversation that ran out of context.",
        "2026-10-10T10:09:00Z",
    )?;
    claude_tools_and_usage(store, a)
}

/// Tool calls and usage inside the Claude session.
fn claude_tools_and_usage(store: &WriterStore, a: &str) -> TestResult {
    let claude = Harness::ClaudeCode;
    for (id, at) in [("f1", "10:01"), ("f2", "10:02"), ("f3", "10:03")] {
        tool(
            store,
            id,
            claude,
            a,
            "Bash",
            "failed",
            &json!({"command": "cd /repo && /opt/bin/herdr-progress report"}),
            &format!("2026-10-10T{at}:00Z"),
        )?;
    }
    tool(
        store,
        "f4",
        claude,
        a,
        "Bash",
        "failed",
        &json!({"command": "ls missing"}),
        "2026-10-10T10:04:00Z",
    )?;
    tool(
        store,
        "ok1",
        claude,
        a,
        "Bash",
        "succeeded",
        &json!({"command": "ls"}),
        "2026-10-10T10:04:10Z",
    )?;
    tool(
        store,
        "m1",
        claude,
        a,
        "mcp__ephra-tools__query",
        "failed",
        &json!({}),
        "2026-10-10T10:04:20Z",
    )?;
    tool(
        store,
        "m2",
        claude,
        a,
        "mcp__ephra-tools__query",
        "succeeded",
        &json!({}),
        "2026-10-10T10:04:30Z",
    )?;
    tool(
        store,
        "r1",
        claude,
        a,
        "Read",
        "running",
        &json!({}),
        "2026-10-10T10:04:40Z",
    )?;
    observe(
        store,
        "sk1",
        claude,
        "tool",
        "2026-10-10T10:04:50Z",
        json!({
            "session_id": a,
            "tool_name": "Skill",
            "skill_name": "unslop",
            "tool_call_id": "tool:sk1",
            "tool_state": "succeeded",
            "tool_started_at": "2026-10-10T10:04:50Z",
        }),
    )?;
    usage(
        store,
        "u1",
        a,
        &json!({"usage_key": "req:1", "input_tokens": 1000, "cache_read_tokens": 900, "output_tokens": 50}),
        "2026-10-10T10:00:30Z",
    )?;
    usage(
        store,
        "u2",
        a,
        &json!({"usage_key": "req:2", "input_tokens": 100, "output_tokens": 10}),
        "2026-10-10T10:05:00Z",
    )?;

    Ok(())
}

/// Two October Codex sessions; the second has tool calls but no assistant messages.
fn codex_sessions(store: &WriterStore) -> TestResult {
    let codex = Harness::Codex;
    let c = "session:c";
    message(
        store,
        "c1",
        codex,
        c,
        "user",
        "hello",
        "2026-10-11T11:00:00Z",
    )?;
    message(
        store,
        "c2",
        codex,
        c,
        "assistant",
        "hi",
        "2026-10-11T11:01:00Z",
    )?;
    tool(
        store,
        "cs1",
        codex,
        c,
        "shell",
        "failed",
        &json!({"command": ["/bin/bash", "-lc", "python3 x.py"]}),
        "2026-10-11T11:00:30Z",
    )?;
    tool(
        store,
        "cm1",
        codex,
        c,
        "mcp:agent-screen:computer",
        "succeeded",
        &json!({}),
        "2026-10-11T11:00:40Z",
    )?;

    let e = "session:e";
    message(
        store,
        "e1",
        codex,
        e,
        "user",
        "build it",
        "2026-10-12T12:00:00Z",
    )?;
    tool(
        store,
        "es1",
        codex,
        e,
        "shell",
        "succeeded",
        &json!({"command": ["/bin/bash", "-lc", "cargo build"]}),
        "2026-10-12T12:02:00Z",
    )?;

    Ok(())
}

/// One September Claude session, outside the October window.
fn old_session(store: &WriterStore) -> TestResult {
    let claude = Harness::ClaudeCode;
    let d = "session:d";
    message(
        store,
        "d1",
        claude,
        d,
        "user",
        "old work",
        "2026-09-01T10:00:00Z",
    )?;
    tool(
        store,
        "d2",
        claude,
        d,
        "Bash",
        "failed",
        &json!({"command": "make"}),
        "2026-09-01T10:00:10Z",
    )?;
    Ok(())
}

fn october() -> std::result::Result<MetricsWindow, Box<dyn std::error::Error>> {
    Ok(MetricsWindow {
        from: Some(Timestamp::parse("2026-10-01T00:00:00Z")?),
        to: Some(Timestamp::parse("2026-11-01T00:00:00Z")?),
        ..MetricsWindow::default()
    })
}

/// Every Claude call is among the session's first ten; herdr-progress and ls run first.
fn claude_curve() -> WarmupCurve {
    WarmupCurve {
        warmup_calls: 8,
        warmup_failures: 5,
        first_use_calls: 2,
        first_use_failures: 2,
        later_use_calls: 3,
        later_use_failures: 2,
        ..WarmupCurve::default()
    }
}

#[test]
fn window_metrics_match_the_synthetic_world() -> TestResult {
    let (_root, store) = world()?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    assert_eq!(
        metrics.harnesses,
        vec![
            HarnessMetrics {
                harness: Harness::ClaudeCode,
                sessions: 1,
                one_shot_sessions: 0,
                finished_tool_calls: 8,
                failed_tool_calls: 5,
                blocked_tool_calls: 0,
                output_error_calls: 0,
                warmup: claude_curve(),
                human_messages: 2,
                interrupts: Some(1),
                corrections: 1,
                compactions: Some(1),
                cache_input_tokens: Some(1000),
                cache_read_tokens: Some(900),
                median_autonomy_seconds: Some(210),
                turn_time: None,
                // Last reply at 10:05:00, next message at 10:06:00.
                person_wait: PersonWait {
                    waits: 1,
                    median_seconds: Some(60),
                    seconds: 60,
                    long_waits: 0,
                },
                file_reads: None,
            },
            HarnessMetrics {
                harness: Harness::Codex,
                sessions: 2,
                one_shot_sessions: 0,
                finished_tool_calls: 3,
                failed_tool_calls: 1,
                blocked_tool_calls: 0,
                output_error_calls: 0,
                warmup: WarmupCurve {
                    warmup_calls: 3,
                    warmup_failures: 1,
                    first_use_calls: 2,
                    first_use_failures: 1,
                    ..WarmupCurve::default()
                },
                human_messages: 2,
                interrupts: None,
                corrections: 0,
                compactions: None,
                cache_input_tokens: None,
                cache_read_tokens: None,
                median_autonomy_seconds: Some(90),
                turn_time: None,
                person_wait: PersonWait::default(),
                file_reads: None,
            },
        ]
    );
    Ok(())
}

#[test]
fn window_programs_servers_projects_and_skills_match_the_synthetic_world() -> TestResult {
    let (_root, store) = world()?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    assert_eq!(
        metrics.repeat_failures,
        vec![RepeatFailure {
            program: "herdr-progress".to_owned(),
            tool_name: "Bash".to_owned(),
            failures: 3,
        }]
    );
    assert_eq!(
        metrics.mcp_servers,
        vec![
            McpServerMetrics {
                server: "ephra-tools".to_owned(),
                calls: 2,
                failed: 1,
                last_succeeded_at: Some("2026-10-10T10:04:30Z".to_owned()),
                failures_since: 0,
            },
            McpServerMetrics {
                server: "agent-screen".to_owned(),
                calls: 1,
                failed: 0,
                last_succeeded_at: Some("2026-10-11T11:00:40Z".to_owned()),
                failures_since: 0,
            },
        ]
    );
    assert_eq!(
        metrics.projects,
        vec![ProjectUsage {
            project: Some("alpha".to_owned()),
            project_path: None,
            sessions: 1,
            input_tokens: 1100,
            output_tokens: 60,
            provider_cost_micros: None,
            models: vec![ModelTokens {
                requests: 2,
                input_tokens: 1100,
                cache_read_tokens: 900,
                output_tokens: 60,
                ..ModelTokens::default()
            }],
            busy_seconds: None,
            person_wait_seconds: 60,
            warmup: claude_curve(),
        }]
    );
    assert_eq!(
        metrics.skills_used,
        BTreeMap::from([("unslop".to_owned(), 1)])
    );
    Ok(())
}

#[test]
fn window_failure_kinds_and_heaviest_sessions_match_the_synthetic_world() -> TestResult {
    let (_root, store) = world()?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    // No failure printed output, so all six (five Claude, one Codex) are `other`.
    assert_eq!(
        metrics.failure_kinds,
        vec![FailureKind {
            kind: "other".to_owned(),
            failures: 6,
            tool_name: "Bash".to_owned(),
            example: None,
        }]
    );
    assert_eq!(
        metrics.heaviest_sessions,
        vec![SessionUsage {
            session_id: "session:a".to_owned(),
            harness: Harness::ClaudeCode,
            title: Some("a".to_owned()),
            project: Some("alpha".to_owned()),
            input_tokens: 1100,
            output_tokens: 60,
            finished_tool_calls: 8,
        }]
    );
    Ok(())
}

#[test]
fn a_server_failing_since_its_last_success_says_so() -> TestResult {
    let (_root, store) = world()?;
    for (id, at) in [("z1", "10:05"), ("z2", "10:06")] {
        tool(
            &store,
            id,
            Harness::ClaudeCode,
            "session:a",
            "mcp__ephra-tools__query",
            "failed",
            &json!({}),
            &format!("2026-10-10T{at}:00Z"),
        )?;
    }
    tool(
        &store,
        "z3",
        Harness::ClaudeCode,
        "session:a",
        "mcp__gone__query",
        "failed",
        &json!({}),
        "2026-10-10T10:07:00Z",
    )?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    let status = |name: &str| {
        metrics
            .mcp_servers
            .iter()
            .find(|row| row.server == name)
            .map(|row| (row.last_succeeded_at.as_deref(), row.failures_since))
    };
    assert_eq!(
        status("ephra-tools"),
        Some((Some("2026-10-10T10:04:30Z"), 2))
    );
    assert_eq!(status("gone"), Some((None, 1)));
    Ok(())
}

/// Waits count only after a minute of work, and those over an hour stand apart.
#[test]
fn agents_wait_for_the_person_after_real_work() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    let claude = Harness::ClaudeCode;
    let s = "session:wait";
    observe(
        &store,
        "w0",
        claude,
        "session",
        "2026-10-10T09:00:00Z",
        json!({"session_id": s, "project": "gamma", "title": "w"}),
    )?;
    for (id, role, at) in [
        ("w1", "user", "09:00:00"),
        ("w2", "assistant", "09:05:00"),
        // Ten minutes after five minutes of work.
        ("w3", "user", "09:15:00"),
        ("w4", "assistant", "09:15:20"),
        // Five minutes, but after a 20-second answer.
        ("w5", "user", "09:20:20"),
        ("w6", "assistant", "09:30:00"),
        // Three hours: away.
        ("w7", "user", "12:30:00"),
        ("w8", "assistant", "12:40:00"),
    ] {
        message(
            &store,
            id,
            claude,
            s,
            role,
            "words",
            &format!("2026-10-10T{at}Z"),
        )?;
    }
    usage(
        &store,
        "w9",
        s,
        &json!({"usage_key": "req:w", "input_tokens": 10, "output_tokens": 1}),
        "2026-10-10T09:05:00Z",
    )?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    assert_eq!(
        metrics.harnesses[0].person_wait,
        PersonWait {
            waits: 1,
            median_seconds: Some(600),
            seconds: 600,
            long_waits: 1,
        }
    );
    assert_eq!(metrics.projects[0].person_wait_seconds, 600);
    Ok(())
}

/// Every agent's shell and file tools feed the same numbers, whatever it calls them.
#[test]
fn commands_and_reads_count_for_every_agent() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    let read = |label: &str| json!({"AbsolutePath": "/a.rs", "StartLine": 1, "toolSummary": label});
    let edit = json!({"TargetFile": "/a.rs", "CodeContent": "x"});
    let test = json!({"CommandLine": "cd /repo && npm test"});
    let calls = [
        ("run_command", "failed", test.clone()),
        ("run_command", "failed", test.clone()),
        ("run_command", "failed", test),
        ("view_file", "succeeded", read("Read it")),
        ("view_file", "succeeded", read("Look again")), // repeated
        ("write_to_file", "succeeded", edit),
        ("view_file", "succeeded", read("Read it")),
    ];
    for (index, (name, state, input)) in calls.iter().enumerate() {
        tool(
            &store,
            &format!("ag{index}"),
            Harness::Antigravity,
            "session:ag",
            name,
            state,
            input,
            &format!("2026-10-10T10:00:0{index}Z"),
        )?;
    }
    for index in 0..3 {
        tool(
            &store,
            &format!("ps{index}"),
            Harness::ClaudeCode,
            "session:ps",
            "PowerShell",
            "failed",
            &json!({"command": "dotnet build"}),
            &format!("2026-10-10T11:00:0{index}Z"),
        )?;
    }
    let metrics = store.reader().setup_metrics(&october()?)?;
    assert_eq!(
        metrics
            .repeat_failures
            .iter()
            .map(|row| (row.program.as_str(), row.tool_name.as_str(), row.failures))
            .collect::<Vec<_>>(),
        vec![("dotnet", "PowerShell", 3), ("npm", "run_command", 3)]
    );
    assert_eq!(
        metrics.harnesses[0].file_reads,
        Some(FileReads {
            reads: 3,
            repeated: 1,
        })
    );
    assert_eq!(metrics.harnesses[0].warmup.later_use_calls, 2);
    Ok(())
}

/// An edit to the file, or an unreadable edit, makes the next read a first read again.
#[test]
fn repeated_reads_exclude_files_edited_since() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    let part = json!({"file_path": "/a.rs", "offset": 1, "limit": 9});
    let shot = json!({"file_path": "/tmp/shot.png"});
    let other_part = json!({"file_path": "/a.rs", "offset": 10, "limit": 9});
    let edit = json!({"bytes": 9000, "preview": "{\"file_path\":\"/a.rs\",\"new_string\":\"x"});
    for (index, (name, state, input)) in [
        ("Read", "succeeded", &part),
        ("Read", "succeeded", &other_part),
        ("Read", "failed", &part),
        ("Read", "succeeded", &shot),
        ("Read", "succeeded", &shot), // a new screenshot under the old name
        ("Read", "succeeded", &part), // repeated
        ("Edit", "succeeded", &edit),
        ("Read", "succeeded", &part),
        ("Read", "succeeded", &part), // repeated
    ]
    .into_iter()
    .enumerate()
    {
        tool(
            &store,
            &format!("rr{index}"),
            Harness::ClaudeCode,
            "session:reads",
            name,
            state,
            input,
            &format!("2026-10-10T10:00:0{index}Z"),
        )?;
    }
    let metrics = store.reader().setup_metrics(&october()?)?;
    assert_eq!(
        metrics.harnesses[0].file_reads,
        Some(FileReads {
            reads: 5,
            repeated: 2,
        })
    );
    Ok(())
}

/// Requests above a list-price threshold stay apart from smaller ones, so neither the
/// project's nor the session's total is priced as one huge request.
#[test]
fn usage_is_grouped_by_request_size() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    for (id, input) in [("p1", 100_000), ("p2", 90_000), ("p3", 300_000)] {
        usage(
            &store,
            id,
            "session:price",
            &json!({"usage_key": id, "model": "gpt-6.1-sol", "input_tokens": input, "output_tokens": 5}),
            "2026-10-10T10:00:00Z",
        )?;
    }
    let expected = vec![(2, 190_000), (1, 300_000)];
    let metrics = store.reader().setup_metrics(&october()?)?;
    let project = metrics.projects[0]
        .models
        .iter()
        .map(|model| (model.requests, model.input_tokens))
        .collect::<Vec<_>>();
    assert_eq!(project, expected);
    let id = cutokyo_domain::SessionId::parse("session:price")?;
    let session = store.model_usage_for(std::slice::from_ref(&id))?[&id]
        .iter()
        .map(|model| (model.requests, model.totals.input_tokens.unwrap_or(0)))
        .collect::<Vec<_>>();
    assert_eq!(session, expected);
    Ok(())
}

#[test]
fn one_shot_sessions_have_one_user_message_and_no_calls() -> TestResult {
    let (_root, store) = world()?;
    message(
        &store,
        "o1",
        Harness::Codex,
        "session:o",
        "user",
        "title this meeting",
        "2026-10-13T09:00:00Z",
    )?;
    message(
        &store,
        "o2",
        Harness::Codex,
        "session:o",
        "assistant",
        "Weekly sync",
        "2026-10-13T09:00:05Z",
    )?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    let one_shot = metrics
        .harnesses
        .iter()
        .map(|row| (row.harness, row.one_shot_sessions))
        .collect::<Vec<_>>();
    assert_eq!(
        one_shot,
        vec![(Harness::ClaudeCode, 0), (Harness::Codex, 1)]
    );
    Ok(())
}

#[test]
fn failure_kinds_take_the_most_specific_cause_and_redact_examples() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    let secret = ["ghp_R7mK2pQ9x", "B4nL6vT8wY1sH3jD5gF0c3c2qPK"].concat();
    let failures = [
        ("k1", "Exit code 137"),
        (
            "k2",
            "Traceback (most recent call last):\nModuleNotFoundError: No module named 'pandas'",
        ),
        (
            "k3",
            "Traceback (most recent call last):\nTimeoutError: timed out",
        ),
        ("k4", "Traceback (most recent call last):\nValueError: bad"),
        ("k5", "Disk quota used up: EDQUOT on /tmp"),
        (
            "k7",
            "MCP error -32602: Input validation error: Invalid arguments for tool computer",
        ),
        (
            "k6",
            &format!("Exit code 1\nGH_TOKEN={secret} fatal: could not read Username"),
        ),
    ];
    for (index, (native, output)) in failures.iter().enumerate() {
        native_tool(
            &store,
            "k",
            native,
            "failed",
            "python3 job.py",
            output,
            &format!("2026-10-20T10:00:{index:02}Z"),
            "gamma",
        )?;
    }
    let metrics = store.reader().setup_metrics(&october()?)?;
    let kinds = metrics
        .failure_kinds
        .iter()
        .map(|row| (row.kind.as_str(), row.failures))
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        vec![
            ("disk_full", 1),
            ("invalid_arguments", 1),
            ("killed", 1),
            ("missing_module", 1),
            ("other", 1),
            ("timeout", 1),
            ("traceback", 1),
        ]
    );
    let other = metrics
        .failure_kinds
        .iter()
        .find(|row| row.kind == "other")
        .and_then(|row| row.example.clone())
        .unwrap_or_default();
    assert!(other.contains("[REDACTED_SECRET]"), "{other}");
    assert!(!other.contains(&secret));
    Ok(())
}

#[test]
fn previous_window_and_harness_filter_bound_every_fact() -> TestResult {
    let (_root, store) = world()?;
    let september = MetricsWindow {
        from: Some(Timestamp::parse("2026-09-01T00:00:00Z")?),
        to: Some(Timestamp::parse("2026-10-01T00:00:00Z")?),
        ..MetricsWindow::default()
    };
    let metrics = store.reader().setup_metrics(&september)?;
    assert_eq!(metrics.harnesses.len(), 1);
    assert_eq!(metrics.harnesses[0].failed_tool_calls, 1);
    assert_eq!(metrics.harnesses[0].human_messages, 1);
    assert!(metrics.repeat_failures.is_empty());
    assert!(metrics.mcp_servers.is_empty());

    let codex = store.reader().setup_metrics(&MetricsWindow {
        harness: Some(Harness::Codex),
        ..october()?
    })?;
    assert_eq!(
        codex
            .harnesses
            .iter()
            .map(|row| row.harness)
            .collect::<Vec<_>>(),
        vec![Harness::Codex]
    );
    assert_eq!(codex.mcp_servers.len(), 1);
    assert!(codex.projects.is_empty());
    assert!(codex.skills_used.is_empty());
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "one synthetic call per line reads best"
)]
fn native_tool(
    store: &WriterStore,
    session: &str,
    native: &str,
    state: &str,
    command: &str,
    output: &str,
    at: &str,
    project: &str,
) -> TestResult {
    observe(
        store,
        &format!("{session}-{native}"),
        Harness::ClaudeCode,
        "tool",
        at,
        json!({
            "session_id": session,
            "project": project,
            "tool_name": "Bash",
            "tool_call_id": format!("tool:{session}:{native}"),
            "native_tool_call_id": native,
            "tool_state": state,
            "tool_started_at": at,
            "tool_input": {"command": command},
            "tool_output": output,
        }),
    )
}

/// Session `y` forks `x`: it repeats x's message, calls and request under the same
/// native IDs, then adds a shell echo and one failure of its own.
fn forked_world()
-> std::result::Result<(tempfile::TempDir, WriterStore), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    for session in ["x", "y"] {
        observe(
            &store,
            &format!("{session}-u1"),
            Harness::ClaudeCode,
            "message",
            "2026-10-20T10:00:00Z",
            json!({
                "session_id": session,
                "project": "beta",
                "message_id": format!("message:{session}:u1"),
                "native_message_id": "u1",
                "role": "user",
                "text": "clean the build",
                "message_created_at": "2026-10-20T10:00:00Z",
            }),
        )?;
        native_tool(
            &store,
            session,
            "t1",
            "failed",
            "rm -rf build",
            "The user doesn't want to proceed with this tool use. The tool use was rejected.",
            "2026-10-20T10:00:10Z",
            "beta",
        )?;
        native_tool(
            &store,
            session,
            "t2",
            "succeeded",
            "frobnicate | tail -3",
            "bash: frobnicate: command not found",
            "2026-10-20T10:00:20Z",
            "beta",
        )?;
        observe(
            &store,
            &format!("{session}-r1"),
            Harness::ClaudeCode,
            "usage",
            "2026-10-20T10:00:30Z",
            json!({
                "session_id": session,
                "project": "beta",
                "usage": {"usage_key": "req:1", "input_tokens": 100, "cache_read_tokens": 50, "output_tokens": 5},
            }),
        )?;
    }
    message(
        &store,
        "y-echo",
        Harness::ClaudeCode,
        "y",
        "user",
        "<bash-stdout>ok</bash-stdout>",
        "2026-10-20T11:00:00Z",
    )?;
    native_tool(
        &store,
        "y",
        "t3",
        "failed",
        "ls nope",
        "ls: cannot access 'nope': No such file or directory",
        "2026-10-20T11:00:10Z",
        "beta",
    )?;
    Ok((root, store))
}

#[test]
fn a_request_a_fork_copied_counts_once_when_sessions_are_added_up() -> TestResult {
    let (_root, store) = forked_world()?;
    let ids = [
        cutokyo_domain::SessionId::parse("x")?,
        cutokyo_domain::SessionId::parse("y")?,
    ];
    let input = |usage: &[crate::store::ModelUsage]| {
        usage
            .iter()
            .filter_map(|model| model.totals.input_tokens)
            .sum::<u64>()
    };
    let overview = store.reader().usage_overview()?;
    assert_eq!(overview.harnesses.len(), 1);
    assert_eq!(overview.harnesses[0].sessions, 2);
    assert_eq!(input(&overview.harnesses[0].models), 100);
    // One session on its own still shows everything it used.
    let each = store.model_usage_for(&ids)?;
    assert_eq!((input(&each[&ids[0]]), input(&each[&ids[1]])), (100, 100));
    Ok(())
}

#[test]
fn the_usage_overview_adds_up_every_session_of_each_harness() -> TestResult {
    let (_root, store) = forked_world()?;
    let at = "2026-10-21T10:00:00Z";
    for (session, harness, usage) in [
        // The same request key in another harness is another request.
        (
            "z",
            Harness::Codex,
            json!({"usage_key": "req:1", "model": "gpt-a", "input_tokens": 7, "output_tokens": 0}),
        ),
        (
            "w",
            Harness::Codex,
            json!({"usage_key": "req:2", "model": "gpt-a", "input_tokens": 3}),
        ),
        // Long requests are priced apart, so they stay apart.
        (
            "w2",
            Harness::Codex,
            json!({"usage_key": "req:3", "model": "gpt-a", "input_tokens": 300_000}),
        ),
    ] {
        let payload = json!({"session_id": session, "usage": usage});
        observe(&store, session, harness, "usage", at, payload)?;
    }
    message(&store, "o1", Harness::OpenCode, "o", "user", "hi", at)?;
    let overview = store.reader().usage_overview()?;
    let seen = overview
        .harnesses
        .iter()
        .map(|usage| {
            let tokens = |model: &crate::store::ModelUsage| {
                (
                    model.requests,
                    model.totals.input_tokens,
                    model.totals.output_tokens,
                )
            };
            (
                usage.harness,
                usage.sessions,
                usage.models.iter().map(tokens).collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        seen,
        vec![
            (Harness::ClaudeCode, 2, vec![(1, Some(100), Some(5))]),
            (
                Harness::Codex,
                3,
                vec![(2, Some(10), Some(0)), (1, Some(300_000), None)]
            ),
            // No usage reported: unknown, not zero.
            (Harness::OpenCode, 1, vec![]),
        ]
    );
    assert_eq!((overview.conflicts, overview.conflict_count), (vec![], 0));
    Ok(())
}

#[test]
fn the_usage_overview_names_the_newest_conflicts_and_counts_the_rest() -> TestResult {
    let (root, store) = forked_world()?;
    for index in 0..23 {
        let id = format!("s{index:02}");
        let at = format!("2026-10-21T10:00:{index:02}Z");
        message(&store, &id, Harness::Codex, &id, "user", "hi", &at)?;
    }
    rusqlite::Connection::open(root.path().join("history.db"))?.execute(
        "UPDATE raw_observations SET confidence = 'conflicting' WHERE harness = 'codex'",
        [],
    )?;
    let overview = store.reader().usage_overview()?;
    assert_eq!(overview.conflict_count, 23);
    assert_eq!(overview.conflicts.len(), 20);
    assert_eq!(overview.conflicts[0].0.as_str(), "s22");
    assert_eq!(overview.conflicts[19].0.as_str(), "s03");
    Ok(())
}

#[test]
fn forked_copies_refusals_and_output_errors_are_counted_apart() -> TestResult {
    let (_root, store) = forked_world()?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    // The output error is reported but is not an agent failure; only `ls nope` is.
    let curve = WarmupCurve {
        warmup_calls: 3,
        warmup_failures: 1,
        first_use_calls: 3,
        first_use_failures: 1,
        ..WarmupCurve::default()
    };
    assert_eq!(
        metrics.harnesses,
        vec![HarnessMetrics {
            harness: Harness::ClaudeCode,
            sessions: 2,
            one_shot_sessions: 0,
            finished_tool_calls: 3,
            failed_tool_calls: 2,
            blocked_tool_calls: 1,
            output_error_calls: 1,
            warmup: curve.clone(),
            human_messages: 1,
            interrupts: Some(0),
            corrections: 0,
            compactions: Some(0),
            cache_input_tokens: Some(100),
            cache_read_tokens: Some(50),
            median_autonomy_seconds: Some(20),
            turn_time: None,
            person_wait: PersonWait::default(),
            file_reads: None,
        }]
    );
    // The refusal is not a failure kind; the forked copy is counted once.
    assert_eq!(
        metrics.failure_kinds,
        vec![FailureKind {
            kind: "missing_file".to_owned(),
            failures: 1,
            tool_name: "Bash".to_owned(),
            example: Some("ls: cannot access 'nope': No such file or directory".to_owned()),
        }]
    );
    assert_eq!(
        metrics.projects,
        vec![ProjectUsage {
            project: Some("beta".to_owned()),
            project_path: None,
            sessions: 1,
            input_tokens: 100,
            output_tokens: 5,
            provider_cost_micros: None,
            models: vec![ModelTokens {
                requests: 1,
                input_tokens: 100,
                cache_read_tokens: 50,
                output_tokens: 5,
                ..ModelTokens::default()
            }],
            busy_seconds: None,
            person_wait_seconds: 0,
            warmup: curve,
        }]
    );
    Ok(())
}

/// The Tool calls panel and the tool error rate describe the same calls.
#[test]
fn tool_statistics_and_samples_count_a_forked_copy_once() -> TestResult {
    use crate::store::{ToolCallFilter, ToolCallOutcome, ToolCallSampleQuery};
    let (_root, store) = forked_world()?;
    let reader = store.reader();
    let metrics = reader.setup_metrics(&october()?)?;
    for filter in [
        ToolCallFilter::default(),
        ToolCallFilter {
            from: Some(Timestamp::parse("2026-10-01T00:00:00Z")?),
            harness: Some(Harness::ClaudeCode),
        },
    ] {
        let stats = reader.tool_call_stats(&filter)?;
        assert_eq!(
            (stats[0].total, stats[0].failed),
            (
                metrics.harnesses[0].finished_tool_calls,
                metrics.harnesses[0].failed_tool_calls
            )
        );
        let page = reader.tool_call_samples(&ToolCallSampleQuery {
            tool_name: "Bash".to_owned(),
            outcome: ToolCallOutcome::Failed,
            filter,
            offset: 0,
            limit: 50,
        })?;
        assert_eq!((page.total, page.samples.len()), (2, 2));
        // The kept copy is the original's.
        assert_eq!(page.samples[1].session_id.as_str(), "x");
    }
    Ok(())
}

#[test]
fn warmup_ends_after_ten_calls_and_programs_are_new_once() -> TestResult {
    let (_root, store) = forked_world()?;
    for call in 0..12 {
        native_tool(
            &store,
            "z",
            &format!("z{call}"),
            if call == 11 { "failed" } else { "succeeded" },
            if call % 2 == 0 {
                "git status"
            } else {
                "cargo test"
            },
            "",
            &format!("2026-10-21T10:00:{call:02}Z"),
            "gamma",
        )?;
    }
    let metrics = store.reader().setup_metrics(&october()?)?;
    let gamma = metrics
        .projects
        .iter()
        .find(|project| project.project.as_deref() == Some("gamma"));
    // gamma has no usage, so it is not a listed project; its calls still shape the harness curve.
    assert!(gamma.is_none());
    let curve = &metrics.harnesses[0].warmup;
    assert_eq!((curve.warmup_calls, curve.warmup_failures), (13, 1));
    assert_eq!((curve.settled_calls, curve.settled_failures), (2, 1));
    assert_eq!((curve.first_use_calls, curve.first_use_failures), (5, 1));
    assert_eq!((curve.later_use_calls, curve.later_use_failures), (10, 1));
    Ok(())
}

/// Where a call stands in its session does not depend on where the window cuts it.
#[test]
fn a_window_that_cuts_a_session_keeps_what_came_before() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    for call in 0..12 {
        tool(
            &store,
            &format!("cut{call}"),
            Harness::ClaudeCode,
            "session:cut",
            "Bash",
            "succeeded",
            &json!({"command": "cargo test"}),
            &format!("2026-09-30T23:59:{call:02}Z"),
        )?;
    }
    let part = json!({"file_path": "/a.rs"});
    for (id, at) in [
        ("cut-r1", "2026-09-30T23:59:30Z"),
        ("cut-r2", "2026-10-01T00:00:10Z"),
    ] {
        let claude = Harness::ClaudeCode;
        tool(
            &store,
            id,
            claude,
            "session:cut",
            "Read",
            "succeeded",
            &part,
            at,
        )?;
    }
    tool(
        &store,
        "cut-new",
        Harness::ClaudeCode,
        "session:cut",
        "Bash",
        "failed",
        &json!({"command": "cargo test"}),
        "2026-10-01T00:00:20Z",
    )?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    let claude = &metrics.harnesses[0];
    assert_eq!(
        (claude.finished_tool_calls, claude.failed_tool_calls),
        (2, 1)
    );
    assert_eq!(
        claude.warmup,
        WarmupCurve {
            settled_calls: 2,
            settled_failures: 1,
            later_use_calls: 1,
            later_use_failures: 1,
            ..WarmupCurve::default()
        }
    );
    assert_eq!(
        claude.file_reads,
        Some(FileReads {
            reads: 1,
            repeated: 1,
        })
    );
    Ok(())
}

#[test]
fn harness_blocked_commands_are_refusals() -> TestResult {
    let (_root, store) = forked_world()?;
    native_tool(
        &store,
        "y",
        "t4",
        "failed",
        "sleep 300 && date",
        "<tool_use_error>Blocked: sleep 300 followed by: date</tool_use_error>",
        "2026-10-20T11:00:20Z",
        "beta",
    )?;
    let metrics = store.reader().setup_metrics(&october()?)?;
    let claude = &metrics.harnesses[0];
    assert_eq!(
        (claude.failed_tool_calls, claude.blocked_tool_calls),
        (3, 2)
    );
    assert_eq!(claude.warmup.warmup_failures, 1);
    Ok(())
}

/// Two folders can share a last name, so each project says where it is.
#[test]
fn projects_that_share_a_name_keep_their_folders() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("metrics", None)?,
    )?;
    for (id, path, tokens) in [("one", "/work/one/api", 200), ("two", "/work/two/api", 100)] {
        observe(
            &store,
            id,
            Harness::ClaudeCode,
            "usage",
            "2026-10-10T10:00:00Z",
            json!({
                "session_id": id,
                "project": "api",
                "project_path": path,
                "usage": {"usage_key": id, "input_tokens": tokens},
            }),
        )?;
    }
    let metrics = store.reader().setup_metrics(&october()?)?;
    assert_eq!(
        metrics
            .projects
            .iter()
            .map(|row| (row.project.as_deref(), row.project_path.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            (Some("api"), Some("/work/one/api")),
            (Some("api"), Some("/work/two/api")),
        ]
    );
    Ok(())
}

#[test]
fn output_patterns_match_their_json_encoding() {
    for pattern in BLOCKED_PREFIXES.iter().chain(&OUTPUT_ERROR_PHRASES) {
        assert_eq!(json!(pattern).to_string(), format!("\"{pattern}\""));
    }
}

#[test]
fn corrections_are_told_from_the_portuguese_no() {
    for text in [
        "No, use the other file",
        "no that's the wrong file",
        "No I meant the second one",
        "no don’t touch it",
        "no no, the other one",
        "no we need the first one",
        "no mate, the other branch",
        "Não, o outro",
        "nao era isso",
    ] {
        assert!(is_correction(text), "{text:?}");
    }
    for text in [
        "No painel, mude a cor do gráfico",
        "no arquivo de config falta uma chave",
        "No total só a primeira parte",
        "no problem, go on",
        "north of the grid",
    ] {
        assert!(!is_correction(text), "{text:?}");
    }
}

#[test]
fn inverted_window_is_rejected() -> TestResult {
    let (_root, store) = world()?;
    let window = MetricsWindow {
        from: Some(Timestamp::parse("2026-10-02T00:00:00Z")?),
        to: Some(Timestamp::parse("2026-10-01T00:00:00Z")?),
        ..MetricsWindow::default()
    };
    let Err(error) = store.reader().setup_metrics(&window) else {
        return Err("inverted window was accepted".into());
    };
    assert_eq!(error.code, ErrorCode::InvalidInput);
    Ok(())
}

#[test]
fn command_program_skips_cd_steps_and_assignments() {
    let cases = [
        (
            "cd /repo && /opt/bin/herdr-progress report",
            Some("herdr-progress"),
        ),
        (
            "'/home/x/my tools/herdr-progress' begin",
            Some("herdr-progress"),
        ),
        ("S=/tmp/a PATH=/bin bun test", Some("bun")),
        ("cd ~/x; git status", Some("git")),
        ("\n  pgrep -af foo | head", Some("pgrep")),
        ("timeout 30 env FOO=1 python3 -m x", Some("python3")),
        ("sleep 45; cd ~/t; node cdp.mjs", Some("node")),
        ("for f in a b; do rg -n x $f; done", Some("rg")),
        ("export X=1\nuv run pytest", Some("uv")),
        ("cd C:\\work; npm test", Some("npm")),
        (
            "Set-Location C:/work; & 'C:\\tools\\dotnet' build",
            Some("dotnet"),
        ),
        ("$env:CI='1'; $out = 'log.txt'; npm run build", Some("npm")),
        ("cd /only", None),
        ("", None),
    ];
    for (command, expected) in cases {
        assert_eq!(command_program(command).as_deref(), expected, "{command:?}");
    }
}

#[test]
fn skills_and_servers_count_for_every_agent() -> TestResult {
    let (_root, store) = world()?;
    let at = "2026-10-20T10:00:00Z";
    let calls = [
        (
            "oc1",
            Harness::OpenCode,
            "my_notes_search",
            json!({"q": "a"}),
        ),
        ("oc2", Harness::OpenCode, "bash", json!({"command": "ls"})),
        ("oc3", Harness::OpenCode, "skill", json!({"name": "pdf"})),
        (
            "ag1",
            Harness::Antigravity,
            "call_mcp_tool",
            json!({"ServerName": "tickets", "ToolName": "list"}),
        ),
        (
            "ag2",
            Harness::Antigravity,
            "view_file",
            json!({"AbsolutePath": "C:\\Users\\me\\.gemini\\config\\skills\\tidy-notes\\SKILL.md"}),
        ),
        (
            "cx1",
            Harness::Codex,
            "shell",
            json!({"command": ["/bin/bash", "-lc", "cat ~/.codex/skills/fleet/SKILL.md"]}),
        ),
    ];
    for (id, harness, name, input) in calls {
        let session = format!("session:{id}");
        message(
            &store,
            &format!("{id}m"),
            harness,
            &session,
            "user",
            "go",
            at,
        )?;
        tool(&store, id, harness, &session, name, "succeeded", &input, at)?;
    }
    let metrics = store.reader().setup_metrics(&MetricsWindow {
        from: Some(Timestamp::parse("2026-10-20T00:00:00Z")?),
        opencode_servers: vec!["my".to_owned(), "my.notes".to_owned()],
        ..MetricsWindow::default()
    })?;
    assert_eq!(
        metrics
            .mcp_servers
            .iter()
            .map(|row| (row.server.as_str(), row.calls))
            .collect::<Vec<_>>(),
        vec![("my.notes", 1), ("tickets", 1)]
    );
    assert_eq!(
        metrics.skills_used.keys().collect::<Vec<_>>(),
        vec!["fleet", "pdf", "tidy-notes"]
    );
    Ok(())
}

#[test]
fn skills_read_names_the_folder_of_each_skill_file() {
    let names = |input| skills_read(input).into_iter().collect::<Vec<_>>();
    assert_eq!(
        names("cat '/a/skills/pdf/SKILL.md' ~/b/jev-qa/SKILL.md"),
        ["jev-qa", "pdf"]
    );
    assert!(names("cat SKILL.md").is_empty());
    assert!(names("ls skills").is_empty());
}

#[test]
fn mcp_server_reads_claude_and_codex_names() {
    assert_eq!(
        mcp_server("mcp__claude_ai_Claude_Docs__batch"),
        Some("claude_ai_Claude_Docs")
    );
    assert_eq!(
        mcp_server("mcp:agent-screen:computer"),
        Some("agent-screen")
    );
    assert_eq!(mcp_server("mcp__broken"), None);
    assert_eq!(mcp_server("Bash"), None);
}

#[test]
fn unused_names_match_plugin_prefixes_and_normalized_servers() {
    let used = BTreeSet::from([
        "anthropic-skills:pdf".to_owned(),
        "unslop".to_owned(),
        "claude_ai_Claude_Docs".to_owned(),
    ]);
    assert_eq!(
        unused_names(
            ["pdf", "unslop", "fleet", "claude.ai Claude Docs", "fleet"],
            &used
        ),
        vec!["fleet".to_owned()]
    );
}
