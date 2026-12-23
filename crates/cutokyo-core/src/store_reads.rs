//! Repeated file reads: how often an agent reads a file part its session already read.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    Result,
    metrics::{Bounds, CALLED_IN_WINDOW_SQL, Forks},
    sqlite_error,
};

/// Native names of file-reading tools.
const READ_TOOLS: [&str; 4] = ["Read", "read", "read_file", "view_file"];
/// Native names of file-changing tools.
const EDIT_TOOLS: [&str; 11] = [
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "Write",
    "edit",
    "edit_file",
    "multi_replace_file_content",
    "replace_file_content",
    "write",
    "write_file",
    "write_to_file",
];
/// Input fields that name the file, across harnesses.
const PATH_FIELDS: [&str; 6] = [
    "file_path",
    "filePath",
    "Path",
    "notebook_path",
    "AbsolutePath",
    "TargetFile",
];
/// Input fields where Antigravity describes a call in words that change every time.
const LABEL_FIELDS: [&str; 2] = ["toolSummary", "toolAction"];

/// Images an agent looks at are mostly screenshots saved over the last one, so reading
/// the same path again shows something new.
const IMAGES: [&str; 5] = ["gif", "jpeg", "jpg", "png", "webp"];

fn is_image(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, kind)| IMAGES.contains(&kind.to_ascii_lowercase().as_str()))
}

/// File reads of one harness in a window.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileReads {
    /// Reads that succeeded, images aside.
    pub reads: u64,
    /// Reads of a file part the session had read before and not edited since. An edit
    /// made through a shell command is not seen.
    pub repeated: u64,
}

/// File parts one session has read, by path.
type Seen = HashMap<String, HashSet<String>>;

/// The file a tool input names. A large input is stored as a cut `preview` of its
/// JSON, so there the name is read from the text.
fn input_path(input: &Value) -> Option<String> {
    let named = PATH_FIELDS
        .iter()
        .find_map(|field| input.get(field)?.as_str())
        .map(str::to_owned);
    named.or_else(|| {
        let preview = input.get("preview")?.as_str()?;
        PATH_FIELDS.iter().find_map(|field| {
            let (_, rest) = preview.split_once(&format!("\"{field}\":"))?;
            serde_json::Deserializer::from_str(rest)
                .into_iter::<String>()
                .next()?
                .ok()
        })
    })
}

/// Counts reads per harness; a harness that called no file tool is absent. A read counts
/// as repeated when the session had read that part at any time, also before the window.
pub(super) fn read_file_reads(
    transaction: &rusqlite::Transaction<'_>,
    bounds: &Bounds,
) -> Result<BTreeMap<String, FileReads>> {
    let tools = READ_TOOLS
        .iter()
        .chain(&EDIT_TOOLS)
        .map(|tool| format!("'{tool}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut statement = transaction
        .prepare(&format!(
            "SELECT s.harness, s.session_id, t.native_tool_call_id, t.tool_name, t.input_json,
                    t.started_at_epoch >= ?1
             FROM sessions s CROSS JOIN tool_calls t
             WHERE t.session_id = s.session_id AND t.started_at_epoch < ?2
               AND (?3 IS NULL OR s.harness = ?3) AND {CALLED_IN_WINDOW_SQL} AND t.state = 'succeeded'
               AND t.tool_name IN ({tools}) AND json_valid(t.input_json)
             ORDER BY s.started_at_epoch, s.session_id, t.started_at_epoch, t.tool_call_id"
        ))
        .map_err(|error| sqlite_error("prepare file reads", &error))?;
    let rows = statement
        .query_map(bounds.params(), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, bool>(5)?,
            ))
        })
        .map_err(|error| sqlite_error("query file reads", &error))?;
    let mut forks = Forks::default();
    let mut output = BTreeMap::<String, FileReads>::new();
    let mut session = String::new();
    let mut seen = Seen::new();
    for row in rows {
        let (harness, session_id, native, tool, input, in_window) =
            row.map_err(|error| sqlite_error("read file reads", &error))?;
        if !forks.keeps(&harness, &session_id, native) {
            continue;
        }
        if session != session_id {
            session = session_id;
            seen.clear();
        }
        let mut input = serde_json::from_str::<Value>(&input).unwrap_or_default();
        if let Some(fields) = input.as_object_mut() {
            fields.retain(|field, _| !LABEL_FIELDS.contains(&field.as_str()));
        }
        let path = input_path(&input);
        if READ_TOOLS.contains(&tool.as_str()) && path.as_deref().is_some_and(is_image) {
            continue;
        }
        // A call before the window is not counted, but what it read was read.
        let mut before = FileReads::default();
        let tally = if in_window {
            output.entry(harness).or_default()
        } else {
            &mut before
        };
        if READ_TOOLS.contains(&tool.as_str()) {
            tally.reads += 1;
            if let Some(path) = path {
                tally.repeated +=
                    u64::from(!seen.entry(path).or_default().insert(input.to_string()));
            }
        } else if let Some(path) = path {
            seen.remove(&path);
        } else {
            // Some file changed, so no earlier read is known to be current.
            seen.clear();
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{input_path, is_image};

    #[test]
    fn images_are_told_apart_by_their_ending() {
        assert!(is_image("/tmp/shot.PNG"));
        assert!(!is_image("/src/png"));
        assert!(!is_image("/src/image.rs"));
    }

    #[test]
    fn a_path_is_found_in_whole_and_cut_inputs() {
        assert_eq!(
            input_path(&json!({"file_path": "/a b.rs", "offset": 3})).as_deref(),
            Some("/a b.rs")
        );
        assert_eq!(
            input_path(&json!({"bytes": 9000, "preview": "{\"file_path\":\"/a.rs\",\"new_str"}))
                .as_deref(),
            Some("/a.rs")
        );
        assert_eq!(
            input_path(&json!({"bytes": 9000, "preview": "{\"content\":\"cut here"})),
            None
        );
    }
}
