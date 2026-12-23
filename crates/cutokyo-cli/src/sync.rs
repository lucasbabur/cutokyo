//! `cutokyo sync`: one command that makes MCP servers, skills and instruction files
//! match across harnesses, or copies them one way, using the inventory use case.
use crate::{CommandSuccess, output::outln, parse_harness, to_value};
use cutokyo_core::app::{Application, InventoryRoots, RuntimePaths, SyncRequest};
use cutokyo_domain::{ContractError, ErrorCode};
use serde_json::Value;
use std::{fs, path::PathBuf};

fn error(message: String) -> ContractError {
    ContractError::new(ErrorCode::InvalidInput, message)
}

#[derive(Debug, clap::Args)]
pub(crate) struct Arguments {
    /// Harness whose copy wins when copies differ.
    #[arg(long, value_parser = ["claude_code", "codex", "opencode", "antigravity"])]
    from: Option<String>,
    /// Copy only into these harnesses, and only what --from has.
    #[arg(long, requires = "from", value_delimiter = ',', value_parser = ["claude_code", "codex", "opencode", "antigravity"])]
    to: Vec<String>,
    /// Copy only this kind of item.
    #[arg(long, value_parser = ["mcp", "skill", "instruction"])]
    only: Option<String>,
    /// Also sync this project's native files, not only user-level ones.
    #[arg(long)]
    project: Option<PathBuf>,
    /// Write the previewed changes, keeping private recovery copies.
    #[arg(long)]
    apply: bool,
}

pub(crate) fn run(
    app: &Application,
    paths: &RuntimePaths,
    arguments: Arguments,
) -> Result<CommandSuccess, ContractError> {
    let Arguments {
        from,
        to,
        only,
        project,
        apply,
    } = arguments;
    let request = SyncRequest {
        source: from.as_deref().map(parse_harness).transpose()?,
        targets: to
            .iter()
            .map(|name| parse_harness(name))
            .collect::<Result<_, _>>()?,
        kind: only,
    };
    // User scope always; a project only when named, never every project ever seen.
    let projects = project
        .map(|project| {
            fs::canonicalize(project)
                .ok()
                .filter(|path| path.is_dir())
                .ok_or_else(|| error("Sync project must be an existing directory".into()))
        })
        .transpose()?
        .into_iter()
        .collect();
    let roots = InventoryRoots::discover(projects).map_err(error)?;
    let recovery = paths.data_dir.join("inventory-recovery");
    let report = app
        .sync_inventory(&roots, &recovery, &request, apply)
        .map_err(error)?;
    let failed = report.actions.iter().any(|a| a.status == "failed");
    Ok(CommandSuccess {
        command: "sync",
        data: to_value(&report)?,
        exit: if failed { 69 } else { 0 },
        render: true,
        note: None,
    })
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn harnesses(value: &Value) -> String {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn rows(data: &Value, key: &str) -> Vec<Value> {
    data.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn render(data: &Value) {
    let applied = data.get("applied").and_then(Value::as_bool) == Some(true);
    let actions = rows(data, "actions");
    outln!(
        "{} (source: {})",
        if applied {
            "Sync applied"
        } else {
            "Sync preview"
        },
        data.get("source")
            .and_then(Value::as_str)
            .unwrap_or("none; differing copies are left alone")
    );
    for action in &actions {
        let status = match text(action, "status") {
            "planned" => "",
            "applied" => " [done]",
            _ => " [FAILED]",
        };
        outln!(
            "  {:7} {:11} {} ({}): {} -> {}{status}",
            text(action, "operation"),
            text(action, "kind"),
            text(action, "name"),
            text(action, "scope"),
            text(action, "from"),
            harnesses(&action["to"]),
        );
        outln!("          {}", text(action, "destination"));
        for field in rows(action, "droppedFields") {
            outln!(
                "          not carried over: {}",
                field.as_str().unwrap_or_default()
            );
        }
        if status == " [FAILED]" {
            outln!("          {}", text(action, "message"));
        }
    }
    for conflict in rows(data, "conflicts") {
        outln!(
            "  conflict {} {} ({}) in {}: {}",
            text(&conflict, "kind"),
            text(&conflict, "name"),
            text(&conflict, "scope"),
            harnesses(&conflict["harnesses"]),
            text(&conflict, "reason"),
        );
    }
    for skip in rows(data, "skipped") {
        outln!(
            "  skipped {} {} ({}) for {}: {}",
            text(&skip, "kind"),
            text(&skip, "name"),
            text(&skip, "scope"),
            text(&skip, "harness"),
            text(&skip, "reason"),
        );
    }
    for notice in rows(data, "notices") {
        outln!("  notice: {}", notice.as_str().unwrap_or_default());
    }
    outln!(
        "  {} already in sync",
        data.get("inSync").and_then(Value::as_u64).unwrap_or(0)
    );
    if !applied && !actions.is_empty() {
        outln!("Run again with --apply to write these changes.");
    }
}
