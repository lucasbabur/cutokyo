//! Antigravity CLI (`agy`) history from its per-conversation transcript logs.
//!
//! Built from transcripts written by `agy` 1.5.27. Each conversation keeps an
//! append-only `brain/<conversation>/.system_generated/logs/transcript_full.jsonl`
//! whose lines are steps with a unique `step_index`: `USER_INPUT` (the prompt, wrapped
//! in `<USER_REQUEST>`), `PLANNER_RESPONSE` (reply text, model, token counts and the
//! tool calls it asked for) and `GENERIC` (one tool result per requested call, in
//! order). Titles, working folders and subagent links live in the sibling
//! `conversation_summaries.db`, which the application reads and hands over as an
//! index. A tool call is named by its result step, the same `stepIdx` that `agy`'s
//! `PostToolUse` hook reports, so live capture and import describe one call. A subagent
//! is a conversation of its own that is not listed: only its usage is read, attributed to
//! the conversation that started it.

use std::{collections::BTreeMap, fs, path::Path};

use cutokyo_domain::{
    Coverage, CoverageState, Harness, OpenedIn, RawObservation, Result, Timestamp,
};
use serde_json::{Map, Value};

use super::{
    Discovery, Draft, Factory, Finish, Line, MAX_TEXT_CHARS, MAX_TOOL_CHARS, ScanContext,
    ScanCursor, ScanOutput, SourceFile, SourceOwner, cap_text, cap_tool_input, cap_words,
    finish_scan, meta_object, mtime_seconds, open_turn, parse_timestamp, project_fields,
    read_chunk, turn_fields,
};

/// Parser identity stored on every observation produced here.
pub const PARSER_VERSION: &str = "history-import-antigravity-v1";
/// Transcript path below one conversation directory.
pub const TRANSCRIPT: &str = ".system_generated/logs/transcript_full.jsonl";
/// Tool calls remembered while their results are still to come.
const MAX_QUEUED_TOOLS: usize = 256;

/// What the conversation index says about one conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conversation {
    /// Native title; often empty.
    pub title: String,
    /// First workspace folder, as an absolute path.
    pub workspace: Option<String>,
    /// A subagent conversation started by another one.
    pub subagent: bool,
    /// For a subagent, the top-level conversation its usage belongs to.
    pub usage_owner: Option<String>,
}

/// Enumerates conversation transcripts. A subagent's transcript carries the conversation
/// that started it as its session, and is left out when that conversation is gone.
#[must_use]
pub fn discover(root: &Path, index: &BTreeMap<String, Conversation>) -> Discovery {
    let brain = root.join("brain");
    let mut discovery = Discovery::default();
    let Ok(entries) = fs::read_dir(&brain) else {
        return discovery;
    };
    discovery.available = true;
    let mut subagents = 0_u64;
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if cutokyo_domain::NativeSessionId::parse(id.clone()).is_err() {
            continue;
        }
        let mut session = id.clone();
        if let Some(conversation) = index.get(&id).filter(|entry| entry.subagent) {
            subagents += 1;
            match &conversation.usage_owner {
                Some(owner) if brain.join(owner).join(TRANSCRIPT).is_file() => {
                    session.clone_from(owner);
                }
                _ => continue,
            }
        }
        let path = entry.path().join(TRANSCRIPT);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        discovery.sources.push(SourceFile {
            key: format!("antigravity:{id}"),
            native_session_key: session,
            size: metadata.len(),
            mtime: mtime_seconds(&metadata),
            path,
            owner: SourceOwner::Agent,
        });
    }
    if subagents > 0 {
        discovery.notes.push(format!(
            "{subagents} Antigravity subagent conversations are not listed; their tokens count in the conversation that started them"
        ));
    }
    discovery
}

/// The first workspace folder of a `workspace_uris` JSON array of `file://` URIs.
#[must_use]
pub fn first_workspace(uris: &str) -> Option<String> {
    let uris: Vec<String> = serde_json::from_str(uris).ok()?;
    uris.iter().find_map(|uri| {
        let path = url::Url::parse(uri).ok()?.to_file_path().ok()?;
        path.is_absolute()
            .then(|| path.to_string_lossy().into_owned())
    })
}

/// The request text inside a `USER_INPUT` step, as `agy` hooks report it.
#[must_use]
pub fn request_text(content: &str) -> &str {
    content
        .split_once("<USER_REQUEST>")
        .and_then(|(_, rest)| rest.split_once("</USER_REQUEST>"))
        .map_or(content, |(request, _)| request)
        .trim()
}

/// Outcome of one tool result: `failed` when the step errored or a command exited
/// non-zero, which `agy` still records as a finished step.
#[must_use]
pub fn tool_state(status: &str, output: &str) -> &'static str {
    match status {
        "ERROR" => "failed",
        "CANCELED" => "cancelled",
        "RUNNING" => "running",
        "DONE" if exit_code(output).is_some_and(|code| code != 0) => "failed",
        "DONE" => "succeeded",
        _ => "unknown",
    }
}

/// The exit code `agy` writes into a shell tool's result.
#[must_use]
pub fn exit_code(output: &str) -> Option<i64> {
    output.lines().find_map(|line| {
        line.trim()
            .strip_prefix("Command exited with code ")?
            .trim_end_matches('.')
            .parse()
            .ok()
    })
}

/// A tool result's body without the `Created At`/`Completed At` header lines.
fn result_body(content: &str) -> &str {
    let mut rest = content;
    while let Some((line, tail)) = rest.split_once('\n') {
        if !(line.starts_with("Created At:") || line.starts_with("Completed At:")) {
            break;
        }
        rest = tail;
    }
    rest.trim()
}

struct Reader<'a> {
    key: &'a str,
    /// The subagent conversation being read, whose usage belongs to `key`.
    subagent: Option<&'a str>,
    factory: Factory,
    ctx: &'a ScanContext,
    meta: Map<String, Value>,
    out: Vec<RawObservation>,
    messages: u64,
}

impl Reader<'_> {
    fn base(&self) -> Map<String, Value> {
        let mut payload = Map::new();
        payload.insert("session_id".into(), self.key.into());
        project_fields(
            self.ctx.workspaces.get(self.key).map(String::as_str),
            &mut payload,
        );
        if let Some(started) = self.meta.get("started_at").and_then(Value::as_str) {
            payload.insert("session_started_at".into(), started.into());
        }
        payload
    }

    fn push(
        &mut self,
        kind: &str,
        event_id: &str,
        at: &Timestamp,
        step: u64,
        payload: Map<String, Value>,
    ) -> Result<()> {
        let observation = self.factory.observation(
            self.key,
            Draft {
                kind,
                event_id,
                observed_at: at,
                sequence: Some(step),
                payload: Value::Object(payload),
            },
        )?;
        self.out.push(observation);
        Ok(())
    }

    fn consume(&mut self, lines: &[Line]) -> Result<(u64, Option<usize>)> {
        let mut malformed = 0_u64;
        for (index, line) in lines.iter().enumerate() {
            if self.out.len() >= self.ctx.max_observations {
                return Ok((malformed, Some(index)));
            }
            let parsed = if line.oversized {
                None
            } else {
                serde_json::from_slice::<Value>(&line.bytes).ok()
            };
            if let Some(step) =
                parsed.filter(|value| value.get("step_index").is_some_and(Value::is_u64))
            {
                self.absorb(&step)?;
            } else if self.subagent.is_some() {
                malformed += 1;
            } else {
                let raw = self.factory.malformed(
                    "antigravity.history.line",
                    self.key,
                    line,
                    &self.ctx.captured_at,
                )?;
                self.out.push(raw);
                malformed += 1;
            }
        }
        Ok((malformed, None))
    }

    fn absorb(&mut self, step: &Value) -> Result<()> {
        let index = step.get("step_index").and_then(Value::as_u64).unwrap_or(0);
        let stamp = step.get("created_at").and_then(Value::as_str);
        if let Some(stamp) = stamp.filter(|stamp| Timestamp::parse(*stamp).is_ok()) {
            self.meta.insert("last_ts".into(), stamp.into());
            if !self.meta.contains_key("started_at") {
                self.meta.insert("started_at".into(), stamp.into());
            }
        }
        let at = parse_timestamp(stamp).unwrap_or_else(|| self.ctx.captured_at.clone());
        let text = |name: &str| step.get(name).and_then(Value::as_str).unwrap_or("");
        if self.subagent.is_some() && text("type") != "PLANNER_RESPONSE" {
            return Ok(());
        }
        match text("type") {
            "USER_INPUT" => {
                open_turn(&mut self.meta, &index.to_string(), &at);
                self.message("user", request_text(text("content")), index, &at)
            }
            "PLANNER_RESPONSE" => {
                if let Some(model) = step.get("model").and_then(Value::as_str) {
                    self.meta.insert("model".into(), model.into());
                }
                if self.subagent.is_none() {
                    self.message("assistant", text("content"), index, &at)?;
                    self.queue_tools(step, &at);
                }
                self.usage(step, index, &at)
            }
            "GENERIC" => self.tool_result(step, index, &at),
            _ => Ok(()),
        }
    }

    fn message(&mut self, role: &str, text: &str, step: u64, at: &Timestamp) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        let (text, truncated) = cap_text(text, MAX_TEXT_CHARS);
        if role == "user" && !self.meta.contains_key("first_prompt") {
            let first = text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("");
            self.meta
                .insert("first_prompt".into(), cap_words(first, 120).into());
        }
        let id = format!("message:antigravity:{}:{step}", self.key);
        let mut payload = self.base();
        turn_fields(&self.meta, "antigravity", self.key, None, &mut payload);
        payload.insert("role".into(), role.into());
        payload.insert("text".into(), text.into());
        payload.insert("message_id".into(), id.clone().into());
        payload.insert("native_message_id".into(), step.to_string().into());
        payload.insert("message_created_at".into(), at.as_str().into());
        if truncated {
            payload.insert("text_truncated".into(), true.into());
        }
        if role == "assistant"
            && let Some(model) = self.meta.get("model").and_then(Value::as_str)
        {
            payload.insert("model".into(), model.into());
        }
        self.push("antigravity.history.message", &id, at, step, payload)?;
        self.messages += 1;
        Ok(())
    }

    /// Remembers the calls a response asked for; their results follow in order.
    /// Queues each call with the time its planner step issued it: the tool's start.
    fn queue_tools(&mut self, step: &Value, issued: &Timestamp) {
        let Some(calls) = step.get("tool_calls").and_then(Value::as_array) else {
            return;
        };
        let queue = self
            .meta
            .entry("queue")
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(queue) = queue.as_array_mut() else {
            return;
        };
        for call in calls {
            let name = call
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let args = call.get("args").cloned().unwrap_or(Value::Null);
            if queue.len() >= MAX_QUEUED_TOOLS {
                queue.remove(0);
            }
            queue.push(serde_json::json!([
                cap_text(name, 200).0,
                cap_tool_input(name, &args),
                issued.as_str()
            ]));
        }
    }

    fn tool_result(&mut self, step: &Value, index: u64, at: &Timestamp) -> Result<()> {
        let Some(call) = self
            .meta
            .get_mut("queue")
            .and_then(Value::as_array_mut)
            .filter(|queue| !queue.is_empty())
            .map(|queue| queue.remove(0))
        else {
            return Ok(());
        };
        let name = call
            .get(0)
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        let status = step.get("status").and_then(Value::as_str).unwrap_or("");
        let content = step.get("content").and_then(Value::as_str).unwrap_or("");
        let output = match step.get("error").and_then(Value::as_str) {
            Some(error) if !error.is_empty() => error,
            _ => result_body(content),
        };
        let mut payload = self.base();
        turn_fields(&self.meta, "antigravity", self.key, None, &mut payload);
        payload.insert("tool_name".into(), name.into());
        payload.insert(
            "tool_call_id".into(),
            format!("tool:antigravity:{}:{index}", self.key).into(),
        );
        payload.insert("native_tool_call_id".into(), index.to_string().into());
        payload.insert("tool_state".into(), tool_state(status, output).into());
        let started = call.get(2).and_then(Value::as_str).unwrap_or(at.as_str());
        payload.insert("tool_started_at".into(), started.into());
        payload.insert("tool_ended_at".into(), at.as_str().into());
        payload.insert(
            "tool_input".into(),
            call.get(1).cloned().unwrap_or(Value::Null),
        );
        if !output.is_empty() {
            payload.insert(
                "tool_output".into(),
                cap_text(output, MAX_TOOL_CHARS).0.into(),
            );
        }
        self.push(
            "antigravity.history.tool_call",
            &format!("tool:{index}"),
            at,
            index,
            payload,
        )
    }

    fn usage(&mut self, step: &Value, index: u64, at: &Timestamp) -> Result<()> {
        let get = |name: &str| step.get(name).and_then(Value::as_u64);
        let (Some(fresh), Some(output)) = (get("input_tokens"), get("output_tokens")) else {
            return Ok(());
        };
        let read = get("cache_read_tokens");
        let mut usage = Map::new();
        // Steps are numbered per conversation, so a subagent's carry its ID.
        let name = self
            .subagent
            .map_or_else(|| index.to_string(), |id| format!("{id}:{index}"));
        usage.insert("usage_key".into(), format!("step-{name}").into());
        // `agy` reports fresh input apart from cache reads; the store's
        // `input_tokens` is total input with the cache counter as its breakdown.
        usage.insert(
            "input_tokens".into(),
            fresh.saturating_add(read.unwrap_or(0)).into(),
        );
        usage.insert("output_tokens".into(), output.into());
        if let Some(read) = read {
            usage.insert("cache_read_tokens".into(), read.into());
        }
        if let Some(model) = self.meta.get("model").and_then(Value::as_str) {
            usage.insert("model".into(), model.into());
        }
        usage.insert("billing_basis".into(), "unknown".into());
        let mut payload = if self.subagent.is_some() {
            // No session facts: the owner's own transcript states those.
            Map::from_iter([("session_id".to_owned(), self.key.into())])
        } else {
            self.base()
        };
        payload.insert("usage".into(), Value::Object(usage));
        self.push(
            "antigravity.history.usage",
            &format!("usage:{name}"),
            at,
            index,
            payload,
        )
    }

    fn session_record(&mut self, title: Option<&str>, finished: bool) -> Result<()> {
        let emitted = self.meta.get("emitted_title").and_then(Value::as_str);
        let changed = finished && title.is_some() && title != emitted;
        if !self.meta.contains_key("started_at") || (!changed && self.out.is_empty()) {
            return Ok(());
        }
        let mut payload = self.base();
        if let Some(title) = title {
            payload.insert("title".into(), title.into());
        }
        if let Some(last) = self.meta.get("last_ts").and_then(Value::as_str) {
            payload.insert("session_ended_at".into(), last.into());
        }
        let app = match self.factory.owner {
            SourceOwner::Agent => OpenedIn::Terminal,
            SourceOwner::T3Code => OpenedIn::T3Code,
        };
        payload.insert("opened_in".into(), app.as_str().into());
        let at = parse_timestamp(self.meta.get("last_ts").and_then(Value::as_str))
            .unwrap_or_else(|| self.ctx.captured_at.clone());
        let event = format!("session:{}:{}", self.out.len(), title.unwrap_or(""));
        self.push("antigravity.history.session", &event, &at, 0, payload)?;
        if let Some(title) = title {
            self.meta.insert("emitted_title".into(), title.into());
        }
        Ok(())
    }
}

/// Reads complete steps from the cursor and projects what is understood.
///
/// # Errors
///
/// Returns an error when the transcript is not a regular file or cannot be read.
pub fn scan(source: &SourceFile, cursor: &ScanCursor, ctx: &ScanContext) -> Result<ScanOutput> {
    let mut chunk = read_chunk(&source.path, cursor, ctx.budget_bytes)?;
    let key = source.native_session_key.as_str();
    let subagent = source
        .key
        .strip_prefix("antigravity:")
        .filter(|conversation| *conversation != key);
    let mut reader = Reader {
        key,
        subagent,
        factory: Factory {
            harness: Harness::Antigravity,
            prefix: "antigravity",
            parser: PARSER_VERSION,
            captured_at: ctx.captured_at.clone(),
            owner: source.owner,
        },
        ctx,
        meta: if chunk.reset {
            Map::new()
        } else {
            meta_object(&cursor.meta)
        },
        out: Vec::new(),
        messages: 0,
    };
    if subagent.is_some() {
        // Never named: `decide` leaves a source that only carries usage alone.
        reader.meta.insert("usage_owner".into(), key.into());
    }
    let lines = std::mem::take(&mut chunk.lines);
    let (malformed, stopped) = reader.consume(&lines)?;
    chunk.lines = lines;
    if let Some(index) = stopped {
        chunk.stop_before(&source.path, index)?;
    }
    // An incomplete last line can stay that way forever; the name does not wait for it.
    let finished = chunk.reached_end || chunk.truncated_tail;
    let indexed = ctx
        .titles
        .get(key)
        .filter(|title| !crate::store::is_placeholder_title(title))
        .cloned();
    let title = indexed.clone().or_else(|| {
        reader
            .meta
            .get("first_prompt")
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    if subagent.is_none() {
        reader.session_record(title.as_deref(), finished)?;
    }
    let mut gaps = vec![
        "Thinking text and thinking tokens are not copied; tool output is capped".to_owned(),
        "Transcripts do not name the agy version that wrote them".to_owned(),
    ];
    if subagent.is_none() && title.is_some() && indexed.is_none() {
        gaps.push("Title derived from the first prompt; the conversation index had none".into());
    }
    if subagent.is_some() {
        gaps.push("Only a subagent's token usage is read".into());
    } else if malformed > 0 || cursor.malformed_lines > 0 {
        gaps.push("Malformed transcript lines are preserved as raw bytes, not projected".into());
    }
    if chunk.truncated_tail {
        gaps.push("an incomplete final line was left for the next scan".into());
    }
    let coverage = Coverage {
        state: CoverageState::Partial,
        scope: "Antigravity local transcript (read-only history import)".to_owned(),
        gaps,
    };
    Ok(finish_scan(Finish {
        chunk: &chunk,
        observations: reader.out,
        meta: reader.meta,
        prior: cursor,
        stamp: source.mtime,
        malformed_new: malformed,
        emitted_messages: reader.messages,
        coverage,
        native_session_key: key,
        unsupported: false,
        note: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_text_unwraps_the_prompt_as_hooks_report_it() {
        let content = "<USER_REQUEST>\nrun the tests\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: now.\n</ADDITIONAL_METADATA>";
        assert_eq!(request_text(content), "run the tests");
        assert_eq!(request_text("  plain prompt \n"), "plain prompt");
    }

    #[test]
    fn a_command_that_exits_non_zero_is_a_failed_call() {
        assert_eq!(
            tool_state(
                "DONE",
                "Command exited with code 2.\n\nCommand output:\nls: no"
            ),
            "failed"
        );
        assert_eq!(
            tool_state("DONE", "Command exited with code 0.\n\nCommand output:\nok"),
            "succeeded"
        );
        assert_eq!(tool_state("DONE", "file contents"), "succeeded");
        assert_eq!(tool_state("ERROR", "denied"), "failed");
        assert_eq!(tool_state("CANCELED", ""), "cancelled");
    }

    #[test]
    fn result_body_drops_the_step_header() {
        let content = "Created At: 2026-12-10T21:28:44-03:00\nCompleted At: 2026-12-10T21:28:44-03:00\nCommand exited with code 0.";
        assert_eq!(result_body(content), "Command exited with code 0.");
    }

    #[test]
    fn first_workspace_reads_file_uris() {
        #[cfg(not(windows))]
        let (uris, path) = (
            r#"["file:///home/me/project","file:///tmp/other"]"#,
            "/home/me/project",
        );
        #[cfg(windows)]
        let (uris, path) = (
            r#"["file:///C:/Users/me/project","file:///C:/tmp/other"]"#,
            r"C:\Users\me\project",
        );
        assert_eq!(first_workspace(uris).as_deref(), Some(path));
        assert_eq!(first_workspace("[]"), None);
        assert_eq!(first_workspace("not json"), None);
    }
}
