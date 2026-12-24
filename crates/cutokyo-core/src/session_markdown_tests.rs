//! Synthetic sessions exported as Markdown.

use cutokyo_domain::{
    CaptureChannel, Confidence, Coverage, CoverageState, Harness, NativeIdentity, ObservationId,
    RawObservation, SourceProvenance, Timestamp,
};
use serde_json::{Value, json};

use crate::{
    redaction::{REDACTION_MARKER, Redactor},
    session_markdown::{render, timeline_order},
    store::{LockOwner, WriterStore},
};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn synthetic_key() -> String {
    ["ghp_R7mK2pQ9x", "B4nL6vT8wY1sH3jD5gF0c3c2qPK"].concat()
}

/// Stores the events as they are, as a version with a weaker filter would have.
fn export(events: &[Value]) -> std::result::Result<String, Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store = WriterStore::open(
        root.path().join("history.db"),
        LockOwner::current("session-markdown", None)?,
    )?;
    let at = "2026-12-16T05:20:00Z";
    for (index, event) in events.iter().enumerate() {
        let mut payload = event.clone();
        payload["session_id"] = json!("session:export");
        let observation = RawObservation {
            observation_id: ObservationId::parse(format!("observation:{index}"))?,
            harness: Harness::ClaudeCode,
            observed_at: Timestamp::parse(at)?,
            kind: "event".to_owned(),
            source: SourceProvenance {
                channel: CaptureChannel::HookOrPlugin,
                captured_at: Timestamp::parse(at)?,
                native: NativeIdentity {
                    event_id: Some(index.to_string()),
                    resume_id: None,
                    session_key: "session:export".to_owned(),
                    sequence: None,
                },
                parser_version: "session-markdown-test-1".to_owned(),
                confidence: Confidence::Observed,
                coverage: Coverage {
                    state: CoverageState::Complete,
                    scope: "synthetic session".to_owned(),
                    gaps: vec![],
                },
            },
            payload,
        };
        store.ingest_observation(&format!("{index}.jsonl"), &observation)?;
    }
    let detail = store
        .session_detail(&cutokyo_domain::SessionId::parse("session:export")?)?
        .ok_or("the session was not stored")?;
    Ok(render(&detail, &Redactor::new()?))
}

fn message(id: &str, role: &str, text: &str, at: &str) -> Value {
    json!({"message_id": format!("message:{id}"), "role": role, "text": text, "message_created_at": at})
}

fn tool(input: &Value, output: &Value) -> Value {
    json!({
        "tool_call_id": "tool:1", "tool_name": "mcp__docs__read", "tool_state": "succeeded",
        "tool_started_at": "2026-12-16T05:21:00Z", "tool_input": input, "tool_output": output,
    })
}

#[test]
fn a_session_reads_from_top_to_bottom() -> TestResult {
    let mut prompt = message(
        "1",
        "user",
        "The login test fails.\n\nFix it.",
        "2026-12-16T02:20:30-03:00",
    );
    prompt["title"] = json!("Fix the <Login> test\nin auth_flow");
    prompt["branch"] = json!("fix/login");
    let markdown = export(&[
        message("2", "assistant", "Fixed.", "2026-12-16T05:23:00Z"),
        json!({
            "agent_run_id": "agent:1", "agent_name": "Explore", "agent_state": "succeeded",
            "agent_started_at": "2026-12-16T05:22:00Z",
        }),
        tool(&json!({"command": "npm test"}), &json!("12 passed\n")),
        prompt,
    ])?;
    assert_eq!(
        markdown,
        "# Fix the \\<Login> test in auth\\_flow

- Agent: Claude Code
- Branch: `fix/login`
- Started: 2026-12-16 05:20 UTC
- Session: `session:export`

## User · 2026-12-16 05:20 UTC

> The login test fails.
>
> Fix it.

### Tool: `mcp__docs__read` (succeeded) · 2026-12-16 05:21 UTC

Input:

```json
{
  \"command\": \"npm test\"
}
```

Result:

```text
12 passed
```

### Subagent: `Explore` (succeeded) · 2026-12-16 05:22 UTC

## Assistant · 2026-12-16 05:23 UTC

> Fixed.
"
    );
    Ok(())
}

#[test]
fn no_part_of_an_exported_session_keeps_an_api_key() -> TestResult {
    let key = synthetic_key();
    let mut prompt = message(
        "1",
        "user",
        &format!("Use {key} to log in"),
        "2026-12-16T05:20:00Z",
    );
    prompt["title"] = json!(format!("Log in with {key}"));
    prompt["branch"] = json!(format!("try/{key}"));
    // The key sits across the point where a long result is cut.
    let long = format!(
        "{} GH_TOKEN={key} {}",
        "word ".repeat(1_995),
        "word ".repeat(2_000)
    );
    let markdown = export(&[
        prompt,
        tool(
            &json!({"command": format!("export GH_TOKEN={key}\ngh auth status"), "env": {"token": key}}),
            &json!(long),
        ),
        json!({
            "agent_run_id": "agent:1", "agent_name": format!("agent {key}"),
            "agent_state": "succeeded", "agent_started_at": "2026-12-16T05:22:00Z",
        }),
    ])?;
    assert!(!markdown.contains(&key), "{markdown}");
    assert!(!markdown.contains(&key[..12]), "{markdown}");
    assert!(
        markdown.matches(REDACTION_MARKER).count() >= 5,
        "{markdown}"
    );
    Ok(())
}

#[test]
fn a_session_without_messages_says_so() -> TestResult {
    let markdown = export(&[json!({})])?;
    assert!(markdown.starts_with("# Untitled session\n"), "{markdown}");
    assert!(
        markdown.ends_with("\nThis session has no readable messages.\n"),
        "{markdown}"
    );
    Ok(())
}

#[test]
fn code_fences_in_recorded_text_do_not_end_the_block_around_them() -> TestResult {
    let markdown = export(&[
        message(
            "1",
            "assistant",
            "# Plan\n```rust\nfn main() {}",
            "2026-12-16T05:20:00Z",
        ),
        tool(
            &json!({"file": "README.md"}),
            &json!("````md\n```sh\nls\n```\n````"),
        ),
    ])?;
    assert!(
        markdown.contains("\n> # Plan\n> ```rust\n> fn main() {}\n\n### Tool"),
        "{markdown}"
    );
    assert!(
        markdown.contains("\n`````text\n````md\n```sh\nls\n```\n````\n`````\n"),
        "{markdown}"
    );
    Ok(())
}

#[test]
fn a_large_result_is_cut_and_says_how_much_is_missing() -> TestResult {
    let markdown = export(&[tool(
        &json!({"truncated": true, "bytes": 9000, "preview": "{\"content\":\"start"}),
        &json!("é".repeat(10_250)),
    )])?;
    assert!(
        markdown.contains("```text\n{\"content\":\"start\n```\n\n_Only the start was recorded, of 9000 bytes in all._\n"),
        "{markdown}"
    );
    assert!(
        markdown.ends_with("é\n```\n\n_Cut here: 250 more characters._\n"),
        "{markdown}"
    );
    Ok(())
}

#[test]
fn text_the_filter_cannot_check_is_left_out() -> TestResult {
    let unchecked = "word ".repeat(crate::redaction::MAX_REDACTION_INPUT_BYTES / 5 + 1);
    let markdown = export(&[
        message("1", "user", &unchecked, "2026-12-16T05:20:00Z"),
        message("2", "assistant", "Done.", "2026-12-16T05:21:00Z"),
    ])?;
    assert!(!markdown.contains("word word"));
    assert!(
        markdown.contains("_Left out: the secret filter could not check this text._"),
        "{markdown}"
    );
    assert!(markdown.contains("> Done."), "{markdown}");
    Ok(())
}

#[test]
fn a_prompt_comes_before_its_second_only_tools() -> TestResult {
    let prompt = Timestamp::parse("2026-12-11T04:41:35.355Z")?;
    let tool = Timestamp::parse("2026-12-11T04:41:35Z")?;
    let later = Timestamp::parse("2026-12-11T04:41:35.900Z")?;
    let next = Timestamp::parse("2026-12-11T04:41:36Z")?;
    let expected = [
        timeline_order(&prompt, true),
        timeline_order(&tool, false),
        timeline_order(&later, false),
        timeline_order(&next, false),
    ];
    let mut keys = expected;
    keys.reverse();
    keys.sort_unstable();
    assert_eq!(keys, expected);
    Ok(())
}
