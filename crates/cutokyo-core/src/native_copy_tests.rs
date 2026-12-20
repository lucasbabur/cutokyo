//! Deletes invented sessions from temporary homes, and checks the neighbours survive.
use std::{collections::BTreeMap, error::Error};

use serde_json::json;

use super::*;
use crate::app::T3CodeFolders;

type TestResult = std::result::Result<(), Box<dyn Error>>;

const GONE: &str = "11111111-aaaa-4bbb-8ccc-000000000001";
const KEPT: &str = "11111111-aaaa-4bbb-8ccc-000000000002";
const CHILD: &str = "11111111-aaaa-4bbb-8ccc-000000000003";

fn roots(home: &Path) -> HistoryRoots {
    HistoryRoots {
        claude: home.join("claude"),
        codex: home.join("codex"),
        opencode: home.join("data/opencode"),
        antigravity: home.join("antigravity"),
        t3_code: T3CodeFolders::default(),
    }
}

/// Writes a file last changed an hour ago, so its session does not look open.
fn write(path: &Path, text: &str) -> TestResult {
    fs::create_dir_all(path.parent().ok_or("no parent")?)?;
    fs::write(path, text)?;
    fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(SystemTime::now() - Duration::from_hours(1))?;
    Ok(())
}

fn no_program(_name: &str) -> Option<PathBuf> {
    None
}

/// Every file below `folder` with its content.
fn tree(folder: &Path) -> std::result::Result<BTreeMap<PathBuf, Vec<u8>>, std::io::Error> {
    let mut files = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(path.clone(), fs::read(path)?);
            }
        }
    }
    Ok(files)
}

fn claude_session(claude: &Path, id: &str) -> TestResult {
    let project = claude.join("projects/-work");
    write(&project.join(format!("{id}.jsonl")), id)?;
    write(&project.join(id).join("subagents/agent-1.jsonl"), id)?;
    write(&claude.join("file-history").join(id).join("a@v1"), id)?;
    write(&claude.join("session-env").join(id).join("env"), id)?;
    // The same session, resumed from another folder.
    write(
        &claude.join("projects/-other").join(format!("{id}.jsonl")),
        id,
    )
}

#[test]
fn claude_code_files_go_and_every_other_byte_stays() -> TestResult {
    let home = tempfile::tempdir()?;
    let roots = roots(home.path());
    let claude = &roots.claude;
    claude_session(claude, KEPT)?;
    let quoting = format!(
        "{}\nnot json {GONE}\n",
        json!({"display": format!("look at {GONE}"), "sessionId": KEPT})
    );
    write(&claude.join("history.jsonl"), &quoting)?;
    let before = tree(home.path())?;

    claude_session(claude, GONE)?;
    let own = json!({"display": "private", "sessionId": GONE});
    write(
        &claude.join("history.jsonl"),
        &format!("{own}\n{quoting}{own}\n"),
    )?;
    let copy = find(Harness::ClaudeCode, GONE, &roots, &no_program);
    assert_eq!(copy.blocked(), None);
    assert_eq!(copy.items().len(), 6, "{:#?}", copy.items());
    assert!(copy.items()[0].starts_with("2 prompts in "));
    delete(&copy, GONE, &roots, &no_program)?;

    assert_eq!(tree(home.path())?, before);
    assert!(
        find(Harness::ClaudeCode, GONE, &roots, &no_program)
            .items()
            .is_empty()
    );
    Ok(())
}

#[test]
fn an_open_recent_or_changed_session_is_left_alone() -> TestResult {
    let home = tempfile::tempdir()?;
    let roots = roots(home.path());
    claude_session(&roots.claude, GONE)?;
    let previewed = find(Harness::ClaudeCode, GONE, &roots, &no_program);

    // This test is a running process.
    let running = roots.claude.join("sessions/1.json");
    write(
        &running,
        &json!({"pid": std::process::id(), "sessionId": GONE}).to_string(),
    )?;
    let before = tree(home.path())?;
    let open = find(Harness::ClaudeCode, GONE, &roots, &no_program);
    assert!(open.blocked().is_some_and(|reason| reason.contains("open")));
    assert!(delete(&previewed, GONE, &roots, &no_program).is_err());
    assert_eq!(tree(home.path())?, before);
    fs::remove_file(running)?;

    // A new file since the preview.
    let added = roots.claude.join("tasks").join(GONE).join("1.json");
    write(&added, "{}")?;
    assert!(delete(&previewed, GONE, &roots, &no_program).is_err());
    assert!(added.exists());

    // Written to a moment ago.
    let transcript = roots
        .claude
        .join("projects/-work")
        .join(format!("{GONE}.jsonl"));
    fs::write(&transcript, "new")?;
    let recent = find(Harness::ClaudeCode, GONE, &roots, &no_program);
    assert!(recent.blocked().is_some());
    assert!(delete(&recent, GONE, &roots, &no_program).is_err());
    assert!(transcript.exists());
    Ok(())
}

#[test]
fn an_id_that_is_not_a_plain_name_finds_nothing() -> TestResult {
    let home = tempfile::tempdir()?;
    let roots = roots(home.path());
    claude_session(&roots.claude, GONE)?;
    for id in ["", ".", "..", "../projects", "a/b", "*"] {
        for harness in [Harness::ClaudeCode, Harness::Antigravity] {
            assert!(find(harness, id, &roots, &no_program).items().is_empty());
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_is_refused_and_its_target_survives() -> TestResult {
    let home = tempfile::tempdir()?;
    let roots = roots(home.path());
    let target = home.path().join("elsewhere");
    write(&target.join("keep"), "keep")?;
    claude_session(&roots.claude, GONE)?;
    let link = roots.claude.join("session-env").join(GONE);
    fs::remove_dir_all(&link)?;
    std::os::unix::fs::symlink(&target, &link)?;
    let copy = find(Harness::ClaudeCode, GONE, &roots, &no_program);
    assert!(delete(&copy, GONE, &roots, &no_program).is_err());
    assert_eq!(fs::read_to_string(target.join("keep"))?, "keep");
    Ok(())
}

#[cfg(unix)]
fn script(path: &Path, body: &str) -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    fs::write(path, format!("#!/bin/sh\n{body}\n"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn codex_deletes_its_own_session_and_cutokyo_the_prompts_it_leaves() -> TestResult {
    let home = tempfile::tempdir()?;
    let roots = roots(home.path());
    let rollout = |id: &str| {
        roots
            .codex
            .join("sessions/2026/12/19")
            .join(format!("rollout-2026-12-19T10-00-00-{id}.jsonl"))
    };
    for id in [GONE, KEPT] {
        write(&rollout(id), id)?;
    }
    let prompt = |id: &str| format!("{}\n", json!({"session_id": id, "ts": 1, "text": "hi"}));
    let history = roots.codex.join("history.jsonl");
    write(&history, &(prompt(GONE) + &prompt(KEPT)))?;

    let missing = find(Harness::Codex, GONE, &roots, &no_program);
    assert!(
        missing
            .blocked()
            .is_some_and(|reason| reason.contains("codex"))
    );

    let program = home.path().join("codex-cli");
    let find_program = |name: &str| (name == "codex").then(|| program.clone());
    script(&program, "exit 1")?;
    let copy = find(Harness::Codex, GONE, &roots, &find_program);
    assert_eq!(copy.blocked(), None);
    assert!(delete(&copy, GONE, &roots, &find_program).is_err());
    assert!(
        fs::read_to_string(&history)?.contains(GONE),
        "nothing else goes first"
    );

    // Claims success without deleting anything.
    script(&program, "exit 0")?;
    let error = delete(&copy, GONE, &roots, &find_program)
        .err()
        .ok_or("a leftover was not noticed")?;
    assert!(error.message.contains("still keeps"));

    script(
        &program,
        "[ \"$1 $2\" = 'delete --force' ] && rm \"$CODEX_HOME\"/sessions/2026/12/19/*\"$3\".jsonl",
    )?;
    let copy = find(Harness::Codex, GONE, &roots, &find_program);
    delete(&copy, GONE, &roots, &find_program)?;
    assert!(!rollout(GONE).exists() && rollout(KEPT).exists());
    assert_eq!(fs::read_to_string(&history)?, prompt(KEPT));
    Ok(())
}

#[test]
fn antigravity_loses_the_conversation_its_subagents_and_the_indexed_text() -> TestResult {
    let home = tempfile::tempdir()?;
    let roots = roots(home.path());
    let root = &roots.antigravity;
    for id in [GONE, KEPT, CHILD] {
        write(&root.join("brain").join(id).join("plan.md"), id)?;
        write(&root.join("conversations").join(format!("{id}.db")), id)?;
        write(&root.join("annotations").join(format!("{id}.pbtxt")), id)?;
    }
    let prompt = |id: &str| format!("{}\n", json!({"display": "hi", "conversationId": id}));
    write(&root.join("history.jsonl"), &(prompt(KEPT) + &prompt(GONE)))?;
    let index = root.join("conversation_summaries.db");
    let connection = rusqlite::Connection::open(&index)?;
    connection.execute_batch(
        "CREATE TABLE conversation_summaries(conversation_id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', workspace_uris TEXT NOT NULL DEFAULT '', parent_conversation_id TEXT NOT NULL DEFAULT '');
         CREATE VIRTUAL TABLE conversations_fts USING fts5(conversation_id UNINDEXED, user_body);",
    )?;
    for (id, parent, text) in [
        (GONE, "", "marmalade"),
        (CHILD, GONE, "marmalade"),
        (KEPT, "", "keepsake"),
    ] {
        connection.execute(
            "INSERT INTO conversation_summaries(conversation_id, parent_conversation_id) VALUES (?1, ?2)",
            [id, parent],
        )?;
        connection.execute("INSERT INTO conversations_fts VALUES (?1, ?2)", [id, text])?;
    }
    drop(connection);

    let copy = find(Harness::Antigravity, GONE, &roots, &no_program);
    assert_eq!(copy.blocked(), None);
    delete(&copy, GONE, &roots, &no_program)?;

    let left = tree(root)?;
    for (path, bytes) in &left {
        let text = String::from_utf8_lossy(bytes);
        for word in [GONE, CHILD, "marmalade"] {
            assert!(
                !text.contains(word),
                "{word} is still in {}",
                path.display()
            );
        }
    }
    assert!(root.join("brain").join(KEPT).join("plan.md").exists());
    assert_eq!(
        fs::read_to_string(root.join("history.jsonl"))?,
        prompt(KEPT)
    );
    let connection = rusqlite::Connection::open(&index)?;
    let kept: String = connection.query_row(
        "SELECT conversation_id FROM conversations_fts WHERE conversations_fts MATCH 'keepsake'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(kept, KEPT);
    Ok(())
}
