//! Synthetic turns and calls with known lengths.
use super::*;
use crate::store::{LockOwner, MetricsWindow, WriterStore};
use cutokyo_domain::{
    CaptureChannel, Confidence, Coverage, CoverageState, Harness, NativeIdentity, ObservationId,
    RawObservation, SourceProvenance, Timestamp,
};
use serde_json::{Value, json};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn observe(store: &WriterStore, id: &str, kind: &str, at: &str, payload: Value) -> TestResult {
    let observation = RawObservation {
        observation_id: ObservationId::parse(format!("observation:{id}"))?,
        harness: Harness::ClaudeCode,
        observed_at: Timestamp::parse(at)?,
        kind: kind.to_owned(),
        source: SourceProvenance {
            channel: CaptureChannel::HookOrPlugin,
            captured_at: Timestamp::parse(at)?,
            native: NativeIdentity {
                event_id: Some(id.to_owned()),
                resume_id: None,
                session_key: "session:w".to_owned(),
                sequence: None,
            },
            parser_version: "waits-test-1".to_owned(),
            confidence: Confidence::Observed,
            coverage: Coverage {
                state: CoverageState::Complete,
                scope: "synthetic waits".to_owned(),
                gaps: vec![],
            },
        },
        payload,
    };
    store.ingest_observation(&format!("{id}.jsonl"), &observation)?;
    Ok(())
}

/// A finished call from `start` to `end`, both `MM:SS` after 10:00.
fn call(
    store: &WriterStore,
    id: &str,
    tool: &str,
    command: &str,
    output: &str,
    (start, end): (&str, &str),
) -> TestResult {
    let at = format!("2026-10-10T10:{start}Z");
    observe(
        store,
        id,
        "tool",
        &at,
        json!({
            "session_id": "session:w",
            "tool_name": tool,
            "tool_call_id": format!("tool:{id}"),
            "tool_state": if output.is_empty() { "succeeded" } else { "failed" },
            "tool_started_at": at,
            "tool_ended_at": format!("2026-10-10T10:{end}Z"),
            "tool_input": {"command": command},
            "tool_output": output,
        }),
    )
}

#[test]
fn turn_time_splits_by_what_the_agent_waited_for() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("waits", None)?,
    )?;
    observe(
        &store,
        "t1",
        "turn",
        "2026-10-10T10:00:00Z",
        json!({
            "session_id": "session:w",
            "turn_id": "turn:1",
            "sequence": 1,
            "turn_started_at": "2026-10-10T10:00:00Z",
            "turn_ended_at": "2026-10-10T10:20:00Z",
        }),
    )?;
    // Two overlapping builds: 90 seconds of waiting, 120 of program time.
    call(&store, "c1", "Bash", "cargo test", "", ("01:00", "02:00"))?;
    call(
        &store,
        "c2",
        "Bash",
        "cd /r && cargo build",
        "",
        ("01:30", "02:30"),
    )?;
    call(
        &store,
        "c3",
        "Bash",
        "until test -f done; do sleep 5; done",
        "",
        ("03:00", "04:00"),
    )?;
    call(&store, "c4", "Yield", "", "", ("05:00", "10:00"))?;
    call(&store, "c5", "AskUserQuestion", "", "", ("10:00", "12:00"))?;
    call(
        &store,
        "c6",
        "Bash",
        "rm x",
        "The user doesn't want to proceed with this tool use",
        ("12:00", "12:10"),
    )?;
    call(&store, "c7", "Read", "", "", ("13:00", "13:05"))?;
    // Only the first 30 seconds fall inside the turn.
    call(&store, "c8", "PowerShell", "make", "", ("19:30", "21:00"))?;
    call(
        &store,
        "c9",
        "Bash",
        "make",
        "[Tool call interrupted: the session ended before this call's result was recorded",
        ("14:00", "59:00"),
    )?;
    let metrics = store.reader().setup_metrics(&MetricsWindow::default())?;
    assert_eq!(
        metrics.harnesses[0].turn_time,
        Some(TurnTime {
            turn_seconds: 1_200,
            waiting_seconds: 90 + 60 + 300 + 130 + 5 + 30,
            command_seconds: 120,
            polling_seconds: 60,
            agent_seconds: 300,
            person_seconds: 130,
            other_tool_seconds: 5,
        })
    );
    assert_eq!(
        metrics.slow_programs,
        vec![
            SlowProgram {
                program: "cargo".to_owned(),
                tool_name: "Bash".to_owned(),
                calls: 2,
                seconds: 120,
                longest_seconds: 60,
            },
            SlowProgram {
                program: "make".to_owned(),
                tool_name: "PowerShell".to_owned(),
                calls: 1,
                seconds: 90,
                longest_seconds: 90,
            },
        ]
    );
    Ok(())
}

#[test]
fn polling_is_a_command_that_mostly_waits() {
    assert!(is_polling("until test -f x; do sleep 2; done", 40));
    assert!(is_polling("gh run watch 12 --repo a/b", 300));
    assert!(is_polling("gh pr checks 7 --watch", 300));
    assert!(is_polling("sleep 1m && tail log", 61));
    assert!(is_polling("Start-Sleep 60; Get-Content log", 61));
    assert!(!is_polling("npm start & sleep 2; npm test", 90));
    assert!(!is_polling("cargo test", 90));
    assert!(!is_polling("for f in *; do wc $f; done", 3));
}

#[test]
fn time_goes_to_the_program_that_did_the_work() {
    let program = |command: &str| timed_program(&without_heredocs(command));
    let script = "mkdir -p /tmp/a && cat > /tmp/a/x.py <<'EOF'\nimport os\nmake = 1\nEOF\npython3 /tmp/a/x.py";
    assert_eq!(program(script).as_deref(), Some("python3"));
    assert_eq!(
        program("cat log | jq .x").as_deref(),
        Some("jq"),
        "a pipe starts another program"
    );
    assert_eq!(program("cat notes.md").as_deref(), Some("cat"));
    assert_eq!(
        program("sort -u urls | cut -f1 | xargs curl").as_deref(),
        Some("xargs"),
        "text helpers finish at once"
    );
    assert_eq!(
        program("echo $((1 << 3))\ncargo test").as_deref(),
        Some("cargo"),
        "a shift is not a heredoc"
    );
}
