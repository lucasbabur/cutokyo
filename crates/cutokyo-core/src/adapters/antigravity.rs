//! Antigravity CLI (`agy`) live capture: the owned `hooks.json` entry and the
//! projection of each hook delivery.
//!
//! Built from hook payloads delivered by `agy` 1.5.27. `agy` reads hooks from
//! `~/.gemini/config/hooks.json`, an object keyed by hook name, so Cutokyo owns the
//! whole `cutokyo` entry and never edits another one. Each command gets one camelCase
//! JSON object on stdin and must answer with a JSON object on stdout.
//!
//! `PreToolUse` is never registered: in headless `agy -p` runs a `PreToolUse` hook
//! that answers `{}` makes `agy` deny every tool call, and answering `allow` would
//! bypass the user's own permission rules.

use cutokyo_domain::{
    CaptureChannel, Confidence, ContractError, Coverage, CoverageState, ErrorCode, Harness,
    NativeIdentity, ObservationId, RawObservation, Result, SourceProvenance, Timestamp,
};
use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::history::{self, MAX_TEXT_CHARS, MAX_TOOL_CHARS, antigravity as transcript};

/// Parser identity stored on every hook observation.
pub const PARSER_VERSION: &str = "antigravity-hook-v1";
/// The hook name Cutokyo owns in `hooks.json`.
pub const OWNED_HOOK: &str = "cutokyo";
/// Events the owned hook subscribes to.
pub const HOOK_EVENTS: [&str; 4] = ["SessionStart", "PreInvocation", "PostToolUse", "Stop"];

/// The owned `hooks.json` entry that runs `command` for every captured event.
#[must_use]
pub fn owned_hooks(command: &str) -> Value {
    let handler = json!([{ "type": "command", "command": command }]);
    let mut hooks = Map::new();
    for event in HOOK_EVENTS {
        let entry = if event == "PostToolUse" {
            json!([{ "matcher": "*", "hooks": handler }])
        } else {
            handler.clone()
        };
        hooks.insert(event.into(), entry);
    }
    Value::Object(hooks)
}

/// Whether `installed` is the entry for `command`, for any harness version.
#[must_use]
pub fn owns_hooks(installed: &Value, command: &str) -> bool {
    installed
        .pointer("/Stop/0/command")
        .and_then(Value::as_str)
        .is_some_and(|found| {
            super::without_version(found) == super::without_version(command)
                && *installed == owned_hooks(found)
        })
}

/// Whether `installed` is this installation's entry, run by another `cutokyo`.
#[must_use]
pub fn receiver_moved(installed: &Value, command: &str) -> bool {
    installed
        .pointer("/Stop/0/command")
        .and_then(Value::as_str)
        .is_some_and(|found| {
            super::installation(found) == super::installation(command)
                && super::without_version(found) != super::without_version(command)
        })
}

fn text<'a>(payload: &'a Value, name: &str) -> Option<&'a str> {
    payload.get(name).and_then(Value::as_str)
}

fn invalid(field: &str, expected: &str) -> ContractError {
    ContractError::new(
        ErrorCode::InvalidInput,
        "Antigravity hook payload is not understood",
    )
    .at_field(field, expected, "different value; content withheld")
}

/// The conversation that started this one, when the payload comes from a subagent.
#[must_use]
pub fn subagent_owner(payload: &Value) -> Option<&str> {
    let conversation = text(payload, "conversationId")?;
    text(payload, "rootConversationId").filter(|root| portable(root) && *root != conversation)
}

fn portable(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:@".contains(&byte))
}

/// Wraps one hook delivery as immutable evidence.
///
/// # Errors
///
/// Rejects payloads that are not objects or lack a bounded `hookEventName`.
pub fn capture_hook(
    payload: Value,
    version: &str,
    observed_at: Timestamp,
) -> Result<RawObservation> {
    if !payload.is_object() {
        return Err(invalid("payload", "a JSON object"));
    }
    let event = text(&payload, "hookEventName")
        .filter(|event| portable(event) && event.len() <= 128)
        .ok_or_else(|| invalid("hookEventName", "a short event name"))?
        .to_owned();
    let session = text(&payload, "conversationId")
        .filter(|id| portable(id))
        .unwrap_or("antigravity:hook")
        .to_owned();
    // A tool result is one step of one conversation; a repeated delivery of it is
    // the same evidence.
    let event_id = payload
        .get("stepIdx")
        .and_then(Value::as_u64)
        .filter(|_| event == "PostToolUse")
        .map(|step| format!("{session}:step:{step}"));
    let recognized = super::version_at_least(version, "1.5.27");
    let coverage = Coverage {
        state: if recognized {
            CoverageState::Complete
        } else {
            CoverageState::UnknownVersion
        },
        scope: "one Antigravity command-hook delivery".to_owned(),
        gaps: if recognized {
            Vec::new()
        } else {
            vec!["unrecognized agy version; payload retained raw".to_owned()]
        },
    };
    let source = SourceProvenance {
        channel: CaptureChannel::HookOrPlugin,
        captured_at: observed_at.clone(),
        native: NativeIdentity {
            event_id: event_id.clone(),
            // `agy --conversation <conversationId>` resumes exactly this conversation.
            resume_id: text(&payload, "conversationId")
                .filter(|id| portable(id))
                .map(str::to_owned),
            session_key: session.clone(),
            sequence: None,
        },
        parser_version: PARSER_VERSION.to_owned(),
        confidence: if recognized {
            Confidence::Observed
        } else {
            Confidence::Unknown
        },
        coverage,
    };
    source.validate()?;
    let kind = format!("antigravity.hook.{event}");
    let mut hasher = Sha256::new();
    if let Some(id) = &event_id {
        hasher.update(b"native-event\0");
        hasher.update(id.as_bytes());
    } else {
        hasher.update(b"canonical-payload\0");
        hasher.update(kind.as_bytes());
        hasher.update(b"\0");
        hasher.update(session.as_bytes());
        hasher.update(b"\0");
        // `serde_json` maps are ordered, so this encoding is canonical.
        hasher.update(serde_json::to_vec(&payload).map_err(|_| {
            ContractError::new(ErrorCode::Internal, "Antigravity hook could not be encoded")
        })?);
    }
    let mut digest = String::with_capacity(64);
    for byte in hasher.finalize() {
        write!(digest, "{byte:02x}")
            .map_err(|_| ContractError::new(ErrorCode::Internal, "Antigravity hook id failed"))?;
    }
    let observation = RawObservation {
        observation_id: ObservationId::parse(format!("antigravity:sha256:{digest}"))?,
        harness: Harness::Antigravity,
        observed_at,
        kind,
        source,
        payload,
    };
    observation.validate()?;
    Ok(observation)
}

/// The searchable facts one hook delivery establishes: the prompt that starts a
/// turn and each finished tool call. Ids match the transcript import, so a live
/// event and its imported copy describe one message or call.
#[must_use]
pub fn project_hook(payload: &Value) -> Map<String, Value> {
    let mut projection = Map::new();
    if let Some(owner) = subagent_owner(payload) {
        // Kept as evidence of the conversation that started it, and deleted with it.
        projection.insert("session_id".into(), owner.into());
        projection.insert("project_session".into(), false.into());
        return projection;
    }
    let Some(conversation) = text(payload, "conversationId").filter(|id| portable(id)) else {
        return projection;
    };
    projection.insert("session_id".into(), conversation.into());
    if let Some(model) = text(payload, "modelName") {
        projection.insert("model".into(), model.into());
    }
    match text(payload, "hookEventName") {
        // Invocation 0 is the turn's first model call; later ones continue it.
        Some("PreInvocation")
            if payload.get("invocationNum").and_then(Value::as_u64) == Some(0) =>
        {
            let prompt = text(payload, "lastUserInput").unwrap_or("").trim();
            if prompt.is_empty() {
                return projection;
            }
            projection.insert("role".into(), "user".into());
            projection.insert(
                "text".into(),
                history::cap_text(prompt, MAX_TEXT_CHARS).0.into(),
            );
            // The prompt is the last step before the invocation starts.
            if let Some(step) = payload
                .get("initialNumSteps")
                .and_then(Value::as_u64)
                .and_then(|steps| steps.checked_sub(1))
            {
                projection.insert(
                    "message_id".into(),
                    format!("message:antigravity:{conversation}:{step}").into(),
                );
            }
        }
        Some("PostToolUse") => project_tool(payload, conversation, &mut projection),
        _ => {}
    }
    projection
}

fn project_tool(payload: &Value, conversation: &str, projection: &mut Map<String, Value>) {
    let (Some(step), Some(call)) = (
        payload.get("stepIdx").and_then(Value::as_u64),
        payload.get("toolCall"),
    ) else {
        return;
    };
    let name = text(call, "name").unwrap_or("unknown");
    let error = text(payload, "error").unwrap_or("");
    let result = text(payload, "result").unwrap_or("");
    let failed = !error.is_empty() || transcript::exit_code(result).is_some_and(|code| code != 0);
    let output = if error.is_empty() { result } else { error };
    projection.insert("tool_name".into(), history::cap_text(name, 200).0.into());
    projection.insert(
        "tool_call_id".into(),
        format!("tool:antigravity:{conversation}:{step}").into(),
    );
    projection.insert("native_tool_call_id".into(), step.to_string().into());
    projection.insert(
        "tool_state".into(),
        if failed { "failed" } else { "succeeded" }.into(),
    );
    projection.insert(
        "tool_input".into(),
        history::cap_tool_input(name, call.get("args").unwrap_or(&Value::Null)),
    );
    if !output.trim().is_empty() {
        projection.insert(
            "tool_output".into(),
            history::cap_text(output.trim(), MAX_TOOL_CHARS).0.into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delivery(event: &str, extra: &Value) -> Value {
        let mut payload = json!({
            "conversationId": "9f527842-abfa-4325-8156-185987a7c4c9",
            "cwd": "/work/project",
            "hookEventName": event,
            "lastUserInput": "  run the tests \n",
            "modelName": "gemini-4-hydrogen-low",
        });
        if let (Some(target), Some(extra)) = (payload.as_object_mut(), extra.as_object()) {
            target.extend(extra.clone());
        }
        payload
    }

    #[test]
    fn the_owned_entry_never_registers_pre_tool_use() {
        let hooks = owned_hooks("cutokyo native-hook");
        assert!(hooks.get("PreToolUse").is_none());
        assert_eq!(hooks["PostToolUse"][0]["matcher"], "*");
        assert_eq!(hooks["Stop"][0]["command"], "cutokyo native-hook");
    }

    #[test]
    fn the_first_invocation_is_the_prompt_with_its_transcript_step() {
        let projection = project_hook(&delivery(
            "PreInvocation",
            &json!({"invocationNum": 0, "initialNumSteps": 1}),
        ));
        assert_eq!(projection["role"], "user");
        assert_eq!(projection["text"], "run the tests");
        assert_eq!(
            projection["message_id"],
            "message:antigravity:9f527842-abfa-4325-8156-185987a7c4c9:0"
        );
        let later = project_hook(&delivery(
            "PreInvocation",
            &json!({"invocationNum": 1, "initialNumSteps": 3}),
        ));
        assert!(later.get("text").is_none());
    }

    #[test]
    fn a_non_zero_exit_is_a_failed_call_named_by_its_step() -> Result<()> {
        let payload = delivery(
            "PostToolUse",
            &json!({
                "stepIdx": 4,
                "error": "",
                "result": "Command exited with code 2.\n\nCommand output:\nls: no\r\n",
                "toolCall": {"id": "call_1", "name": "run_command", "args": {"CommandLine": "ls /nope"}},
            }),
        );
        let projection = project_hook(&payload);
        assert_eq!(projection["tool_state"], "failed");
        assert_eq!(
            projection["tool_call_id"],
            "tool:antigravity:9f527842-abfa-4325-8156-185987a7c4c9:4"
        );
        assert_eq!(projection["tool_input"]["CommandLine"], "ls /nope");
        let first = capture_hook(
            payload.clone(),
            "1.5.27",
            Timestamp::parse("2026-12-10T21:28:44Z")?,
        )?;
        let again = capture_hook(payload, "1.5.28", Timestamp::parse("2026-12-10T21:29:00Z")?)?;
        assert_eq!(first.observation_id, again.observation_id);
        assert_eq!(first.kind, "antigravity.hook.PostToolUse");
        assert_eq!(
            first.source.native.resume_id.as_deref(),
            Some("9f527842-abfa-4325-8156-185987a7c4c9")
        );
        Ok(())
    }

    #[test]
    fn payloads_without_an_event_are_refused() -> Result<()> {
        let at = Timestamp::parse("2026-12-10T21:28:44Z")?;
        assert!(capture_hook(json!({"conversationId": "c"}), "1.5.27", at.clone()).is_err());
        assert!(capture_hook(json!([1]), "1.5.27", at).is_err());
        Ok(())
    }

    #[test]
    fn observed_hooks_name_the_same_steps_as_the_observed_transcript()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let failed: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/harness/antigravity/v1.5.27/observed-sanitized/hook-PostToolUse-2.json"
        ))?;
        let prompt: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/harness/antigravity/v1.5.27/observed-sanitized/hook-PreInvocation-1.json"
        ))?;
        let lines: Vec<Value> = include_str!(
            "../../../../fixtures/harness/antigravity/v1.5.27/observed-sanitized/transcript_full.jsonl"
        )
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
        let step = |index: u64| {
            lines
                .iter()
                .find(|line| line["step_index"] == index)
                .ok_or("step missing")
        };

        let call = project_hook(&failed);
        assert_eq!(call["tool_state"], "failed");
        assert_eq!(call["native_tool_call_id"], "4");
        let result = step(4)?;
        assert_eq!(result["type"], "GENERIC");
        assert_eq!(
            transcript::tool_state("DONE", result["content"].as_str().unwrap_or("")),
            "failed",
            "the import judges the same step the same way"
        );

        let message = project_hook(&prompt);
        assert_eq!(
            message["message_id"],
            "message:antigravity:00000000-0000-4000-8000-0000000000a1:0"
        );
        assert_eq!(step(0)?["type"], "USER_INPUT");
        assert_eq!(
            transcript::request_text(step(0)?["content"].as_str().unwrap_or("")),
            message["text"].as_str().unwrap_or("")
        );
        Ok(())
    }
}
