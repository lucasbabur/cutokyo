use super::*;
use crate::inventory_management::{config_value, json_value};
use serde_json::json;
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn roots(root: &Path) -> InventoryRoots {
    InventoryRoots {
        home: root.into(),
        claude: root.join(".claude"),
        codex: root.join(".codex"),
        opencode: root.join(".config/opencode"),
        antigravity: root.join(".gemini/config"),
        opencode_config: None,
        opencode_global: None,
        projects: vec![],
        claude_mcp_config: None,
    }
}
fn from(source: Option<Harness>) -> SyncRequest {
    SyncRequest {
        source,
        ..SyncRequest::default()
    }
}
fn write(path: &Path, bytes: &[u8]) -> TestResult {
    fs::create_dir_all(path.parent().ok_or("no parent")?)?;
    fs::write(path, bytes)?;
    Ok(())
}
fn skill(name: &str, body: &str) -> Vec<u8> {
    format!("---\nname: {name}\ndescription: Test skill\n---\n{body}").into_bytes()
}
fn adds(plan: &SyncPlan) -> Vec<(String, Vec<Harness>)> {
    plan.actions
        .iter()
        .map(|a| {
            (
                format!("{} {} {}", a.operation, a.kind, a.name),
                a.to.clone(),
            )
        })
        .collect()
}
/// Every recovery file under `dir`, as text.
fn recovered(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(text) = fs::read_to_string(&path) {
                found.push(text);
            }
        }
    }
    found
}

#[test]
fn missing_copies_are_added_once_and_a_second_run_finds_everything_in_sync() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    let recovery = temp.path().join("recovery");
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"notes":{"command":"node","args":["server.js"]}}}"#,
    )?;
    write(
        &r.claude.join("skills/research/SKILL.md"),
        &skill("research", "# Research"),
    )?;
    write(
        &r.claude.join("skills/research/scripts/run.py"),
        b"print(1)",
    )?;
    write(&r.claude.join("CLAUDE.md"), b"# Rules\n")?;
    write(
        &r.codex.join("config.toml"),
        b"# keep\n[mcp_servers.search]\ncommand = \"search-mcp\"\n",
    )?;
    fs::create_dir_all(&r.opencode)?;

    let plan = preview(&r, &from(None))?;
    let mut planned = adds(&plan);
    planned.sort_by_key(|(label, to)| (label.clone(), format!("{to:?}")));
    assert_eq!(
        planned,
        vec![
            // OpenCode reads CLAUDE.md while it has no AGENTS.md of its own.
            ("add instruction AGENTS.md".into(), vec![Harness::Codex]),
            ("add mcp notes".into(), vec![Harness::Codex]),
            ("add mcp notes".into(), vec![Harness::OpenCode]),
            ("add mcp search".into(), vec![Harness::ClaudeCode]),
            ("add mcp search".into(), vec![Harness::OpenCode]),
            // OpenCode already reads Claude's skills directory.
            ("add skill research".into(), vec![Harness::Codex]),
        ]
    );
    assert!(plan.conflicts.is_empty() && plan.skipped.is_empty());
    assert!(
        !r.codex.join("skills").exists(),
        "preview must not write anything"
    );

    let applied = apply(&r, &recovery, &from(None))?;
    assert!(applied.applied);
    assert!(
        applied.actions.iter().all(|a| a.status == "applied"),
        "{:?}",
        applied.actions
    );
    let codex = fs::read_to_string(r.codex.join("config.toml"))?;
    assert!(codex.contains("# keep"));
    let codex = config_value(&r.codex.join("config.toml"), codex.as_bytes())?;
    assert_eq!(codex["mcp_servers"]["notes"]["args"], json!(["server.js"]));
    let opencode = json_value(&fs::read(r.opencode.join("opencode.json"))?)?;
    assert_eq!(
        opencode["mcp"]["notes"]["command"],
        json!(["node", "server.js"])
    );
    assert_eq!(opencode["mcp"]["search"]["command"], json!(["search-mcp"]));
    let claude = json_value(&fs::read(r.home.join(".claude.json"))?)?;
    assert_eq!(claude["mcpServers"]["search"]["command"], "search-mcp");
    assert_eq!(
        fs::read(r.codex.join("skills/research/scripts/run.py"))?,
        b"print(1)"
    );
    assert!(!r.opencode.join("skills/research").exists());
    assert_eq!(fs::read(r.codex.join("AGENTS.md"))?, b"# Rules\n");
    assert!(!r.opencode.join("AGENTS.md").exists());

    let again = preview(&r, &from(None))?;
    assert!(again.actions.is_empty(), "{:?}", again.actions);
    assert!(again.conflicts.is_empty() && again.skipped.is_empty());
    assert_eq!(again.in_sync, 4);
    Ok(())
}

#[test]
fn differing_copies_conflict_until_a_source_harness_wins() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    let recovery = temp.path().join("recovery");
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"notes":{"command":"node","args":["claude.js"]}}}"#,
    )?;
    let codex_before = b"# keep\n[mcp_servers.notes]\ncommand = \"node\"\nargs = [\"codex.js\"]\n";
    write(&r.codex.join("config.toml"), codex_before)?;
    fs::create_dir_all(&r.opencode)?;

    let report = apply(&r, &recovery, &from(None))?;
    assert!(report.actions.is_empty(), "{:?}", report.actions);
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].name, "notes");
    assert!(report.conflicts[0].reason.contains("--from"));
    assert_eq!(fs::read(r.codex.join("config.toml"))?, codex_before);
    assert!(!r.opencode.join("opencode.json").exists());

    // A source harness without its own copy cannot settle the difference.
    let report = preview(&r, &from(Some(Harness::OpenCode)))?;
    assert_eq!(report.conflicts.len(), 1);
    assert!(report.conflicts[0].reason.contains("OpenCode has none"));

    let report = apply(&r, &recovery, &from(Some(Harness::ClaudeCode)))?;
    let mut done = adds(&report);
    done.sort_by_key(|(label, to)| (label.clone(), format!("{to:?}")));
    assert_eq!(
        done,
        vec![
            ("add mcp notes".into(), vec![Harness::OpenCode]),
            ("replace mcp notes".into(), vec![Harness::Codex]),
        ]
    );
    assert!(report.actions.iter().all(|a| a.status == "applied"));
    let codex = fs::read_to_string(r.codex.join("config.toml"))?;
    assert!(codex.contains("# keep"));
    assert_eq!(
        config_value(&r.codex.join("config.toml"), codex.as_bytes())?["mcp_servers"]["notes"]["args"],
        json!(["claude.js"])
    );
    assert!(
        recovered(&recovery)
            .iter()
            .any(|text| text.contains("codex.js")),
        "the replaced Codex copy is kept for recovery"
    );
    assert!(preview(&r, &from(None))?.actions.is_empty());
    Ok(())
}

#[test]
fn skill_bundle_replacement_keeps_the_old_bundle_and_never_rewrites_links() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    let recovery = temp.path().join("recovery");
    write(
        &r.claude.join("skills/research/SKILL.md"),
        &skill("research", "new"),
    )?;
    write(&r.claude.join("skills/research/new.txt"), b"new asset")?;
    write(
        &r.codex.join("skills/research/SKILL.md"),
        &skill("research", "old"),
    )?;
    write(&r.codex.join("skills/research/old.txt"), b"old asset")?;
    write(
        &r.claude.join("skills/linked/SKILL.md"),
        &skill("linked", "claude"),
    )?;
    let elsewhere = temp.path().join("elsewhere/linked");
    write(&elsewhere.join("SKILL.md"), &skill("linked", "elsewhere"))?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, r.codex.join("skills/linked"))?;

    let report = apply(&r, &recovery, &from(Some(Harness::ClaudeCode)))?;
    let replaced: Vec<_> = report
        .actions
        .iter()
        .filter(|a| a.operation == "replace")
        .collect();
    assert_eq!(replaced.len(), 1, "{:?}", report.actions);
    assert_eq!(replaced[0].name, "research");
    assert_eq!(replaced[0].status, "applied");
    let codex = r.codex.join("skills/research");
    assert_eq!(fs::read(codex.join("SKILL.md"))?, skill("research", "new"));
    assert_eq!(fs::read(codex.join("new.txt"))?, b"new asset");
    assert!(!codex.join("old.txt").exists());
    assert!(recovered(&recovery).iter().any(|t| t == "old asset"));
    assert!(
        fs::read_dir(r.codex.join("skills"))?
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(".cutokyo-")),
        "no staging or tombstone directory is left beside the skills"
    );
    #[cfg(unix)]
    {
        assert!(report.skipped.iter().any(|s| s.name == "linked"
            && s.harness == Harness::Codex
            && s.reason.contains("Linked skill")));
        assert_eq!(
            fs::read(elsewhere.join("SKILL.md"))?,
            skill("linked", "elsewhere")
        );
    }
    Ok(())
}

#[test]
fn disabled_and_cutokyo_owned_servers_are_never_silently_changed() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    let recovery = temp.path().join("recovery");
    fs::create_dir_all(&r.claude)?;
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"cutokyo-search":{"command":"cutokyo","args":["mcp","serve"]}}}"#,
    )?;
    write(
        &r.opencode.join("opencode.json"),
        br#"{"mcp":{"paused":{"type":"local","command":["paused-mcp"],"enabled":false}}}"#,
    )?;
    fs::create_dir_all(&r.codex)?;

    let report = apply(&r, &recovery, &from(None))?;
    assert_eq!(
        adds(&report),
        vec![("add mcp paused".into(), vec![Harness::Codex])]
    );
    let codex = config_value(
        &r.codex.join("config.toml"),
        &fs::read(r.codex.join("config.toml"))?,
    )?;
    assert_eq!(codex["mcp_servers"]["paused"]["enabled"], json!(false));
    assert!(codex["mcp_servers"].get("cutokyo-search").is_none());
    assert!(report.skipped.iter().any(|s| s.name == "paused"
        && s.harness == Harness::ClaudeCode
        && s.reason.contains("disabled")));
    let claude = json_value(&fs::read(r.home.join(".claude.json"))?)?;
    assert!(claude["mcpServers"].get("paused").is_none());
    Ok(())
}

#[test]
fn fields_one_format_cannot_hold_are_not_differences_in_either_direction() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    let recovery = temp.path().join("recovery");
    // Several names so both hash orders of the Claude and Codex copies occur.
    let names = ["s1", "s2", "s3", "s4", "s5", "s6"];
    let claude: serde_json::Map<String, serde_json::Value> = names
        .iter()
        .map(|n| ((*n).to_owned(), json!({"command":"node","args":["x.js"]})))
        .collect();
    write(
        &r.home.join(".claude.json"),
        json!({ "mcpServers": claude }).to_string().as_bytes(),
    )?;
    let mut codex = String::new();
    for n in names {
        writeln!(codex, "[mcp_servers.{n}]")?;
        writeln!(
            codex,
            "command = \"node\"\nargs = [\"x.js\"]\nenabled = true"
        )?;
        writeln!(codex, "cwd = \"/srv/{n}\"")?;
    }
    write(&r.codex.join("config.toml"), codex.as_bytes())?;
    write(&r.opencode.join("opencode.json"), b"{}")?;
    for source in [None, Some(Harness::ClaudeCode), Some(Harness::Codex)] {
        let plan = preview(&r, &from(source))?;
        assert!(
            plan.conflicts.is_empty(),
            "{source:?}: {:?}",
            plan.conflicts
        );
        assert!(
            plan.actions.iter().all(|a| a.operation == "add"),
            "{source:?}: {:?}",
            plan.actions
        );
    }
    apply(&r, &recovery, &from(None))?;
    let codex_after = fs::read_to_string(r.codex.join("config.toml"))?;
    assert_eq!(
        codex_after, codex,
        "Codex keeps cwd, which Claude cannot hold"
    );
    Ok(())
}

#[test]
fn a_server_turned_off_in_claude_settings_is_copied_turned_off() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"paused":{"command":"paused-mcp"}}}"#,
    )?;
    write(
        &r.claude.join("settings.json"),
        br#"{"deniedMcpServers":[{"serverName":"paused"}]}"#,
    )?;
    fs::create_dir_all(&r.codex)?;
    fs::create_dir_all(&r.opencode)?;
    let report = apply(&r, &temp.path().join("recovery"), &from(None))?;
    assert!(report.actions.iter().all(|a| a.status == "applied"));
    let codex = config_value(
        &r.codex.join("config.toml"),
        &fs::read(r.codex.join("config.toml"))?,
    )?;
    assert_eq!(codex["mcp_servers"]["paused"]["enabled"], json!(false));
    let opencode = json_value(&fs::read(r.opencode.join("opencode.json"))?)?;
    assert_eq!(opencode["mcp"]["paused"]["enabled"], json!(false));
    assert!(preview(&r, &from(None))?.actions.is_empty());
    Ok(())
}

#[test]
fn a_replace_names_the_fields_it_removes_from_the_replaced_copy() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"notes":{"command":"node","args":["new.js"]}}}"#,
    )?;
    write(
        &r.codex.join("config.toml"),
        b"[mcp_servers.notes]\ncommand = \"node\"\nargs = [\"old.js\"]\nenabled_tools = [\"read\"]\n",
    )?;
    write(&r.opencode.join("opencode.json"), b"{}")?;
    let plan = preview(&r, &from(Some(Harness::ClaudeCode)))?;
    let replace = plan
        .actions
        .iter()
        .find(|a| a.operation == "replace")
        .ok_or("replace planned")?;
    assert!(
        replace
            .dropped_fields
            .iter()
            .any(|f| f.starts_with("enabled_tools: only in the replaced copy")),
        "{:?}",
        replace.dropped_fields
    );
    Ok(())
}

#[test]
fn a_source_harness_with_two_different_copies_settles_nothing() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"dup":{"command":"one"}}}"#,
    )?;
    write(
        &r.claude.join("mcp.json"),
        br#"{"mcpServers":{"dup":{"command":"two"}}}"#,
    )?;
    fs::create_dir_all(&r.codex)?;
    let plan = preview(&r, &from(Some(Harness::ClaudeCode)))?;
    assert!(plan.actions.is_empty(), "{:?}", plan.actions);
    assert_eq!(plan.conflicts.len(), 1);
    assert!(
        plan.conflicts[0]
            .reason
            .contains("more than one different copy")
    );
    Ok(())
}

#[test]
fn project_instructions_sync_through_the_root_files_every_harness_reads() -> TestResult {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    let mut r = roots(temp.path());
    r.projects = vec![project.clone()];
    write(&project.join("CLAUDE.md"), b"# Project rules\n")?;
    // Claude's separate .claude/CLAUDE.md layer is its own file, not a copy.
    write(&project.join(".claude/CLAUDE.md"), b"# Local layer\n")?;
    fs::create_dir_all(&r.claude)?;
    let plan = preview(&r, &from(None))?;
    let instructions: Vec<_> = plan
        .actions
        .iter()
        .filter(|a| a.kind == "instruction")
        .collect();
    assert_eq!(instructions.len(), 1, "{:?}", plan.actions);
    assert_eq!(
        instructions[0].to,
        vec![Harness::Codex, Harness::OpenCode, Harness::Antigravity]
    );
    assert_eq!(
        Path::new(&instructions[0].destination),
        project.join("AGENTS.md")
    );
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    apply(&r, &temp.path().join("recovery"), &from(None))?;
    assert_eq!(fs::read(project.join("AGENTS.md"))?, b"# Project rules\n");
    assert!(!project.join(".codex").exists() && !project.join(".opencode").exists());
    assert_eq!(
        fs::read(project.join(".claude/CLAUDE.md"))?,
        b"# Local layer\n"
    );
    assert!(preview(&r, &from(None))?.actions.is_empty());
    Ok(())
}

/// Copying skills from one harness to others is one way, skills only, and ignores
/// skills Claude Code has already deleted.
#[test]
fn copying_skills_to_named_harnesses_leaves_everything_else_alone() -> TestResult {
    let temp = tempfile::tempdir()?;
    let r = roots(temp.path());
    let recovery = temp.path().join("recovery");
    let path = |root: &Path, name: &str| root.join(format!("skills/{name}/SKILL.md"));
    write(&path(&r.claude, "research"), &skill("research", "# New"))?;
    write(&path(&r.claude, "shared"), &skill("shared", "# Claude"))?;
    write(
        &r.claude.join("skills/.trash/1/research/SKILL.md"),
        &skill("research", "# Deleted"),
    )?;
    write(&path(&r.codex, "shared"), &skill("shared", "# Codex"))?;
    write(&path(&r.codex, "mine"), &skill("mine", "# Only Codex"))?;
    write(&r.claude.join("CLAUDE.md"), b"# Rules\n")?;
    write(
        &r.home.join(".claude.json"),
        br#"{"mcpServers":{"notes":{"command":"node"}}}"#,
    )?;
    let request = SyncRequest {
        source: Some(Harness::ClaudeCode),
        targets: vec![Harness::Codex, Harness::Antigravity],
        kind: Some("skill".into()),
    };

    let plan = preview(&r, &request)?;
    assert_eq!(
        adds(&plan),
        vec![
            ("add skill research".into(), vec![Harness::Codex]),
            ("add skill research".into(), vec![Harness::Antigravity]),
            ("replace skill shared".into(), vec![Harness::Codex]),
            ("add skill shared".into(), vec![Harness::Antigravity]),
        ]
    );
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    let applied = apply(&r, &recovery, &request)?;
    assert!(applied.actions.iter().all(|a| a.status == "applied"));
    for root in [&r.codex, &r.antigravity] {
        assert_eq!(fs::read(path(root, "shared"))?, skill("shared", "# Claude"));
        assert_eq!(
            fs::read(path(root, "research"))?,
            skill("research", "# New")
        );
    }
    assert!(recovered(&recovery).iter().any(|t| t.contains("# Codex")));
    assert!(!path(&r.claude, "mine").exists() && !path(&r.antigravity, "mine").exists());
    assert!(!r.codex.join("AGENTS.md").exists() && !r.codex.join("config.toml").exists());
    assert!(preview(&r, &request)?.actions.is_empty());

    let without_source = SyncRequest {
        source: None,
        ..request
    };
    assert!(preview(&r, &without_source).is_err());
    Ok(())
}
