//! One stored session as Markdown, to paste into a pull request or a note.

use std::fmt::Write as _;

use cutokyo_domain::{Harness, MessageRole, RunState, Timestamp};
use serde_json::Value;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

use crate::{
    redaction::{RedactionBoundary, Redactor},
    store::SessionDetail,
};

/// Most characters shown of one tool input or result.
const MAX_TOOL_CHARS: usize = 10_000;

/// Where one event goes in a session's timeline.
///
/// Sources stamp events at different precision (a hook in milliseconds, a
/// transcript in whole seconds), so a second-only tool reads as `.000` and would
/// sort before the millisecond prompt that started it. Order by second, put a
/// user prompt first within its second, then by full precision; with a stable
/// sort, remaining ties keep stored (capture) order.
#[must_use]
pub fn timeline_order(at: &Timestamp, is_prompt: bool) -> (i64, bool, i128) {
    (at.unix_timestamp(), !is_prompt, at.unix_timestamp_nanos())
}

/// Writes the session's messages, tool calls, subagents and summary in timeline order.
/// All recorded text passes the secret filter again here: it may have been stored before
/// the filter knew a kind of key.
pub(crate) fn render(detail: &SessionDetail, guard: &Redactor) -> String {
    let session = &detail.session;
    let filtered = |text: &str| filter(guard, text).unwrap_or_else(|| "unavailable".to_owned());
    let mut out = String::new();
    let title = session
        .title
        .as_deref()
        .map_or_else(|| "Untitled session".to_owned(), filtered);
    let _ = writeln!(out, "# {}\n", escape(&title));
    let _ = writeln!(out, "- Agent: {}", harness_name(session.harness));
    for (label, value) in [
        ("Project", &session.project_name),
        ("Branch", &session.branch),
    ] {
        if let Some(value) = value {
            let _ = writeln!(out, "- {label}: {}", code(&filtered(value)));
        }
    }
    let _ = writeln!(out, "- Started: {}", utc(&session.started_at));
    let _ = writeln!(out, "- Session: {}", code(session.session_id.as_str()));

    let mut events = Vec::new();
    for message in &detail.messages {
        let author = match &message.role {
            MessageRole::User => "User".to_owned(),
            MessageRole::Assistant => "Assistant".to_owned(),
            MessageRole::System => "System".to_owned(),
            MessageRole::Tool => "Tool message".to_owned(),
            MessageRole::Unknown(role) => format!("Message from {}", code(&filtered(role))),
        };
        events.push((
            timeline_order(&message.created_at, message.role == MessageRole::User),
            format!(
                "## {author} · {}\n\n{}",
                utc(&message.created_at),
                quote(guard, message.text.as_deref())
            ),
        ));
    }
    for tool in &detail.tool_calls {
        let mut text = format!(
            "### Tool: {} ({}) · {}\n",
            code(&tool.tool_name),
            state_name(tool.state),
            utc(&tool.started_at)
        );
        for (label, value) in [("Input", &tool.input), ("Result", &tool.output)] {
            if let Some(value) = value {
                let _ = write!(text, "\n{label}:\n\n{}", tool_block(guard, value));
            }
        }
        events.push((timeline_order(&tool.started_at, false), text));
    }
    for agent in &detail.agent_runs {
        let name = agent
            .agent_name
            .as_deref()
            .map_or_else(|| "unnamed".to_owned(), |name| code(&filtered(name)));
        events.push((
            timeline_order(&agent.started_at, false),
            format!(
                "### Subagent: {name} ({}) · {}\n",
                state_name(agent.state),
                utc(&agent.started_at)
            ),
        ));
    }
    if let Some(summary) = &detail.summary {
        events.push((
            timeline_order(&summary.created_at, false),
            format!(
                "## Summary · {}\n\n{}",
                utc(&summary.created_at),
                quote(guard, Some(&summary.text))
            ),
        ));
    }
    if events.is_empty() {
        out.push_str("\nThis session has no readable messages.\n");
    }
    events.sort_by_key(|(order, _)| *order);
    for (_, text) in events {
        out.push('\n');
        out.push_str(&text);
    }
    out
}

/// The text without secrets, or `None` when the filter could not check all of it.
fn filter(guard: &Redactor, text: &str) -> Option<String> {
    guard
        .redact_text(RedactionBoundary::Export, text)
        .ok()
        .map(|redacted| redacted.value)
}

const WITHHELD: &str = "_Left out: the secret filter could not check this text._\n";

/// A message as a quote. Its own headings stay inside, and so does a code fence that
/// it never closes.
fn quote(guard: &Redactor, text: Option<&str>) -> String {
    let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
        return "_No readable text._\n".to_owned();
    };
    let Some(text) = filter(guard, text) else {
        return WITHHELD.to_owned();
    };
    let mut out = String::new();
    for line in text.trim_end().lines() {
        let _ = writeln!(out, "{}", format!("> {line}").trim_end());
    }
    out
}

/// One tool input or result as a code block.
fn tool_block(guard: &Redactor, value: &Value) -> String {
    // Each string on its own first, where a key is not broken up by JSON escapes; then
    // the text as it will read, where a field name can give a password away.
    let checked = guard
        .redact_json(RedactionBoundary::Export, value)
        .ok()
        .and_then(|redacted| {
            let (text, language, stored_bytes) = tool_text(&redacted.value);
            Some((filter(guard, &text)?, language, stored_bytes))
        });
    let Some((text, language, stored_bytes)) = checked else {
        return WITHHELD.to_owned();
    };
    // Cut only after filtering: half a key is no longer recognized as one.
    let (shown, hidden) = match text.char_indices().nth(MAX_TOOL_CHARS) {
        Some((end, _)) => (&text[..end], text[end..].chars().count()),
        None => (text.as_str(), 0),
    };
    let fence = "`".repeat(longest_backtick_run(shown).max(2) + 1);
    let mut out = format!("{fence}{language}\n{}\n{fence}\n", shown.trim_end());
    if hidden > 0 {
        let _ = writeln!(out, "\n_Cut here: {hidden} more characters._");
    }
    if let Some(bytes) = stored_bytes {
        let _ = writeln!(
            out,
            "\n_Only the start was recorded, of {bytes} bytes in all._"
        );
    }
    out
}

/// The readable text of a tool value, its fence language, and the full size when the
/// history import kept only a preview of it.
fn tool_text(value: &Value) -> (String, &'static str, Option<u64>) {
    if let Value::String(text) = value {
        return (text.clone(), "text", None);
    }
    if value["truncated"] == true
        && let (Some(preview), Some(bytes)) = (value["preview"].as_str(), value["bytes"].as_u64())
    {
        return (preview.to_owned(), "text", Some(bytes));
    }
    (format!("{value:#}"), "json", None)
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|letter| letter != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A name as inline code, where `mcp__docs__read` is not read as bold.
fn code(text: &str) -> String {
    let text = one_line(text);
    let marks = "`".repeat(longest_backtick_run(&text) + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{marks}{pad}{text}{pad}{marks}")
}

/// Plain text on one line, with nothing left for Markdown or HTML to act on.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for letter in one_line(text).chars() {
        if matches!(letter, '\\' | '`' | '*' | '_' | '[' | '<' | '&') {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}

fn utc(at: &Timestamp) -> String {
    OffsetDateTime::parse(at.as_str(), &Rfc3339)
        .ok()
        .and_then(|time| time.to_offset(UtcOffset::UTC).format(&Rfc3339).ok())
        .map_or_else(
            || at.as_str().to_owned(),
            |time| {
                let minute: String = time.replace('T', " ").chars().take(16).collect();
                format!("{minute} UTC")
            },
        )
}

const fn harness_name(harness: Harness) -> &'static str {
    match harness {
        Harness::ClaudeCode => "Claude Code",
        Harness::Codex => "Codex",
        Harness::OpenCode => "OpenCode",
        Harness::Antigravity => "Antigravity",
    }
}

const fn state_name(state: RunState) -> &'static str {
    match state {
        RunState::Running => "running",
        RunState::Succeeded => "succeeded",
        RunState::Failed => "failed",
        RunState::Cancelled => "cancelled",
        RunState::Unknown => "unknown",
    }
}
