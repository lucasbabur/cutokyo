//! Plain text for people. `--json` stays the interface for programs.

use std::fmt::Write as _;

use serde_json::Value;

/// Text for one finished command.
pub(crate) fn text(command: &str, data: &Value) -> String {
    let mut out = String::new();
    match (command, data) {
        ("sessions.list" | "sessions.search", Value::Array(sessions)) => {
            for session in sessions {
                push_session(&mut out, session);
            }
            let _ = writeln!(out, "{}", count(sessions.len(), "session"));
        }
        ("sessions.show", data) if data["session"].is_object() => {
            push_session(&mut out, &data["session"]);
            if data["usage"].is_object() {
                out.push_str("usage\n");
                push_value(&mut out, &data["usage"], 1);
            }
        }
        ("inventory.list", data) if data["items"].is_array() => {
            let items = data["items"].as_array().map_or(&[][..], Vec::as_slice);
            for item in items {
                let _ = writeln!(
                    out,
                    "{:<12} {}  [{}]\n  {}\n  {}",
                    field(item, "kind"),
                    field(item, "name"),
                    item["harnesses"]
                        .as_array()
                        .map_or_else(String::new, |names| {
                            names
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        }),
                    field(item, "origin"),
                    field(item, "id"),
                );
            }
            let _ = writeln!(out, "{}", count(items.len(), "item"));
        }
        // These names are typed back into `config get` and `config set`.
        ("config.list", Value::Object(fields)) if fields.values().all(|v| inline(v).is_some()) => {
            for (key, value) in fields {
                let _ = writeln!(out, "{key} = {value}");
            }
        }
        (_, Value::Array(items)) if items.is_empty() => out.push_str("None.\n"),
        (_, data) => push_value(&mut out, data, 0),
    }
    out
}

fn count(amount: usize, noun: &str) -> String {
    format!("{amount} {noun}{}", if amount == 1 { "" } else { "s" })
}

fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("unknown")
}

fn push_session(out: &mut String, session: &Value) {
    let started: String = field(session, "started_at")
        .replace('T', " ")
        .chars()
        .take(16)
        .collect();
    let branch = session["branch"]
        .as_str()
        .map_or_else(String::new, |branch| format!(" ({branch})"));
    let _ = writeln!(
        out,
        "{started}  {}  {}{branch}\n  {}",
        field(session, "harness"),
        field(session, "project_name"),
        session["title"].as_str().unwrap_or("Untitled session"),
    );
    for found in session["matches"].as_array().into_iter().flatten() {
        if found["source"] != "title" {
            let _ = writeln!(out, "  > {}", field(found, "text").replace('\n', " "));
        }
    }
    let _ = writeln!(out, "  {}\n", field(session, "session_id"));
}

fn push_value(out: &mut String, value: &Value, depth: usize) {
    let pad = "  ".repeat(depth);
    match value {
        Value::Object(fields) => {
            // Evidence hashes fill screens; `--json` has them.
            for (key, value) in fields.iter().filter(|(key, _)| *key != "observation_ids") {
                let label = label(key);
                if let Some(line) = inline(value) {
                    let _ = writeln!(out, "{pad}{label}: {line}");
                } else {
                    let _ = writeln!(out, "{pad}{label}:");
                    push_value(out, value, depth + 1);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(line) = inline(item) {
                    let _ = writeln!(out, "{pad}- {line}");
                } else {
                    let mut block = String::new();
                    push_value(&mut block, item, depth + 1);
                    // The first field sits on the dash, as in any list.
                    let _ = write!(out, "{pad}- {}", block.trim_start());
                }
            }
        }
        Value::String(text) => {
            for line in text.lines() {
                let _ = writeln!(out, "{pad}{line}");
            }
        }
        other => {
            let _ = writeln!(out, "{pad}{}", inline(other).unwrap_or_default());
        }
    }
}

/// A value that fits after its label.
fn inline(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("—".into()),
        Value::Bool(flag) => Some(if *flag { "yes" } else { "no" }.into()),
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) if !text.contains('\n') => Some(text.clone()),
        Value::Array(items) if items.is_empty() => Some("none".into()),
        Value::Object(fields) if fields.is_empty() => Some("none".into()),
        _ => None,
    }
}

/// `recoveryPending` and `recovery_pending` both read as "recovery pending".
fn label(key: &str) -> String {
    let mut words = String::new();
    let mut lower = false;
    for letter in key.chars() {
        if letter == '_' {
            words.push(' ');
        } else if letter.is_uppercase() && lower {
            words.push(' ');
            words.extend(letter.to_lowercase());
        } else {
            words.push(letter);
        }
        lower = letter.is_lowercase() || letter.is_ascii_digit();
    }
    words
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::text;

    #[test]
    fn nested_results_read_as_plain_text() {
        let data = json!({
            "recoveryPending": false,
            "actions": ["Leave hooks unchanged"],
            "issues": [],
            "items": [{"name": "a", "size": 2}],
            "content": "one\ntwo",
        });
        assert_eq!(
            text("capture-setup", &data),
            "actions:\n  - Leave hooks unchanged\ncontent:\n  one\n  two\nissues: none\nitems:\n  - name: a\n    size: 2\nrecovery pending: no\n"
        );
        assert_eq!(text("plugin.list", &json!([])), "None.\n");
    }

    #[test]
    fn a_session_shows_its_match_and_the_id_other_commands_take() {
        let data = json!([{
            "session_id": "s-1", "harness": "codex", "project_name": "proj", "branch": "main",
            "started_at": "2026-12-16T05:20:26.4Z", "title": "Fix it",
            "observation_ids": ["obs:1"],
            "matches": [
                {"source": "title", "text": "Fix it"},
                {"source": "transcript", "text": "…please\nfix it"},
            ],
        }]);
        assert_eq!(
            text("sessions.search", &data),
            "2026-12-16 05:20  codex  proj (main)\n  Fix it\n  > …please fix it\n  s-1\n\n1 session\n"
        );
    }
}
