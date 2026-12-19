//! Application use case: delete one session from the agent that recorded it.
//!
//! Cutokyo's own copy is only one of them, so forgetting a session means deleting the
//! agent's too. An agent that can delete its own session is asked to (`codex delete`,
//! `opencode session delete`); the others keep plain files named after the session, which
//! are removed here. Nothing is guessed: every path is built from the exact session ID, a
//! preview lists each one, and a copy that changed since the preview is not touched.

use std::{
    collections::BTreeSet,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

use cutokyo_domain::{ContractError, ErrorCode, Harness, Result, SessionId};
use serde_json::Value;

use crate::{
    adapters::history::codex,
    app::{Application, HistoryRoots, LocalCore},
    store::{
        DeletionReceipt, SearchResult, antigravity_conversations, delete_antigravity_conversations,
        opencode_session_tree,
    },
};

/// A session written to this recently may still be open in its agent.
const ACTIVE: Duration = Duration::from_mins(2);
/// Longest wait for an agent's own delete command.
const COMMAND_TIMEOUT: Duration = Duration::from_mins(1);
/// Attempts to rewrite a prompt-history file other sessions are appending to.
const REWRITE_ATTEMPTS: u8 = 5;

/// What an agent still keeps of one session, and how it would be deleted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeCopy {
    harness: Harness,
    ids: BTreeSet<String>,
    commands: Vec<NativeCommand>,
    prompts: Vec<(PathBuf, usize)>,
    indexes: Vec<PathBuf>,
    /// Files and folders; the transcript comes last, so an interrupted deletion can
    /// still be found and finished.
    files: Vec<PathBuf>,
    blocked: Option<String>,
}

/// The agent's own delete command for one of its data folders.
#[derive(Clone, Debug, Eq, PartialEq)]
struct NativeCommand {
    program: &'static str,
    arguments: Vec<String>,
    variable: &'static str,
    folder: PathBuf,
}

impl NativeCopy {
    fn new(harness: Harness) -> Self {
        Self {
            harness,
            ids: BTreeSet::new(),
            commands: Vec::new(),
            prompts: Vec::new(),
            indexes: Vec::new(),
            files: Vec::new(),
            blocked: None,
        }
    }

    /// A copy that could not be looked up, so it cannot be deleted either.
    #[must_use]
    pub fn unavailable(harness: Harness, reason: &str) -> Self {
        Self {
            blocked: Some(reason.to_owned()),
            ..Self::new(harness)
        }
    }

    /// Everything that would be deleted, one readable line each; empty when the agent
    /// keeps nothing that Cutokyo can find.
    #[must_use]
    pub fn items(&self) -> Vec<String> {
        let commands = self.commands.iter().map(|command| {
            format!(
                "{} {}, in {}",
                command.program,
                command.arguments.join(" "),
                command.folder.display()
            )
        });
        let prompts = self.prompts.iter().map(|(path, lines)| {
            let noun = if *lines == 1 { "prompt" } else { "prompts" };
            format!("{lines} {noun} in {}", path.display())
        });
        let indexes = self
            .indexes
            .iter()
            .map(|path| format!("Its rows in {}", path.display()));
        let files = self.files.iter().map(|path| path.display().to_string());
        commands
            .chain(prompts)
            .chain(indexes)
            .chain(files)
            .collect()
    }

    /// Why the copy cannot be deleted now.
    #[must_use]
    pub fn blocked(&self) -> Option<&str> {
        self.blocked.as_deref()
    }

    /// What stays after the deletion.
    #[must_use]
    pub fn disclosure(&self) -> String {
        format!(
            "Copies can remain in your backups, in other sessions that quote or continue this one, in temporary files {} made, and in unused database or disk space until it is overwritten.",
            agent_name(self.harness)
        )
    }

    fn block(&mut self, reason: String) {
        self.blocked.get_or_insert(reason);
    }

    fn block_if_active(&mut self, changed: Option<SystemTime>) {
        let recent = changed
            .and_then(|changed| SystemTime::now().duration_since(changed).ok())
            .is_some_and(|age| age < ACTIVE);
        if recent {
            self.block(format!(
                "{} used this session in the last two minutes. Close it there, then try again.",
                agent_name(self.harness)
            ));
        }
    }

    fn add_file(&mut self, path: PathBuf) {
        if fs::symlink_metadata(&path).is_ok() {
            self.files.push(path);
        }
    }

    fn add_prompts(&mut self, path: PathBuf) {
        let lines = fs::read(&path).map_or(0, |bytes| {
            lines(&bytes).filter(|line| self.owns_prompt(line)).count()
        });
        if lines > 0 {
            self.prompts.push((path, lines));
        }
    }

    /// Whether a prompt-history line belongs to the session.
    fn owns_prompt(&self, line: &[u8]) -> bool {
        let key = match self.harness {
            Harness::ClaudeCode => "sessionId",
            Harness::Codex => "session_id",
            _ => "conversationId",
        };
        // Parsing only lines that mention the ID keeps a long history quick.
        std::str::from_utf8(line).is_ok_and(|text| self.ids.iter().any(|id| text.contains(id)))
            && serde_json::from_slice::<Value>(line).is_ok_and(|value| {
                value[key]
                    .as_str()
                    .is_some_and(|owner| self.ids.contains(owner))
            })
    }
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split_inclusive(|byte| *byte == b'\n')
}

fn agent_name(harness: Harness) -> &'static str {
    match harness {
        Harness::ClaudeCode => "Claude Code",
        Harness::Codex => "Codex",
        Harness::OpenCode => "OpenCode",
        Harness::Antigravity => "Antigravity",
    }
}

fn changed(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

/// Finds an agent's program; tests supply their own.
type FindProgram<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

/// Lists what `harness` keeps of the session `id`.
fn find(harness: Harness, id: &str, roots: &HistoryRoots, program: FindProgram<'_>) -> NativeCopy {
    let mut copy = NativeCopy::new(harness);
    // The ID becomes a file name, so anything but a plain name finds nothing.
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    if id.is_empty() || !id.bytes().all(plain) {
        return copy;
    }
    copy.ids.insert(id.to_owned());
    let folders = |own: &PathBuf, extra: &[PathBuf]| {
        std::iter::once(own)
            .chain(extra)
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    match harness {
        Harness::ClaudeCode => {
            for folder in folders(&roots.claude, &roots.t3_code.claude) {
                find_claude(&mut copy, &folder, id);
            }
        }
        Harness::Codex => {
            for folder in folders(&roots.codex, &roots.t3_code.codex) {
                find_codex(&mut copy, folder, id);
            }
        }
        Harness::OpenCode => find_opencode(&mut copy, &roots.opencode, id),
        Harness::Antigravity => {
            for folder in folders(&roots.antigravity, &roots.t3_code.antigravity) {
                find_antigravity(&mut copy, &folder, id);
            }
        }
    }
    if let Some(command) = copy.commands.first()
        && program(command.program).is_none()
    {
        copy.block(format!(
            "Cutokyo cannot find the command {}, which deletes {}'s copy.",
            command.program,
            agent_name(harness)
        ));
    }
    copy
}

fn find_claude(copy: &mut NativeCopy, folder: &Path, id: &str) {
    if claude_is_open(folder, id) {
        copy.block("Claude Code still has this session open. Close it there first.".to_owned());
    }
    copy.add_prompts(folder.join("history.jsonl"));
    for store in ["file-history", "session-env", "tasks"] {
        copy.add_file(folder.join(store).join(id));
    }
    copy.add_file(folder.join("debug").join(format!("{id}.txt")));
    // A session resumed from another folder has a transcript under each project.
    let mut projects = fs::read_dir(folder.join("projects"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|project| project.path())
        .collect::<Vec<_>>();
    projects.sort();
    for project in projects {
        let transcript = project.join(format!("{id}.jsonl"));
        copy.block_if_active(changed(&transcript));
        copy.add_file(project.join(id));
        copy.add_file(transcript);
    }
}

/// Claude Code records each running process with the session it has open.
fn claude_is_open(folder: &Path, id: &str) -> bool {
    fs::read_dir(folder.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|kind| kind == "json"))
        .filter_map(|entry| serde_json::from_slice::<Value>(&fs::read(entry.path()).ok()?).ok())
        .any(|process| {
            process["sessionId"] == id && process["pid"].as_i64().is_none_or(process_runs)
        })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn process_runs(pid: i64) -> bool {
    i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
        .is_some_and(|pid| rustix::process::test_kill_process(pid) != Err(rustix::io::Errno::SRCH))
}

/// Without a way to ask, a recorded process counts as running.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn process_runs(_pid: i64) -> bool {
    true
}

/// Rollouts of one thread, saved or archived.
fn codex_rollouts(folder: &Path, id: &str) -> Vec<PathBuf> {
    let suffix = format!("-{id}.jsonl");
    let archived = fs::read_dir(folder.join("archived_sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(&suffix))
        });
    codex::discover(folder)
        .0
        .sources
        .into_iter()
        .filter(|source| source.native_session_key == id)
        .map(|source| source.path)
        .chain(archived)
        .collect()
}

fn find_codex(copy: &mut NativeCopy, folder: PathBuf, id: &str) {
    // `codex delete` leaves the session's lines in its prompt history.
    copy.add_prompts(folder.join("history.jsonl"));
    let rollouts = codex_rollouts(&folder, id);
    for rollout in &rollouts {
        copy.block_if_active(changed(rollout));
    }
    if !rollouts.is_empty() {
        copy.commands.push(NativeCommand {
            program: "codex",
            arguments: vec!["delete".to_owned(), "--force".to_owned(), id.to_owned()],
            variable: "CODEX_HOME",
            folder,
        });
    }
}

fn find_opencode(copy: &mut NativeCopy, folder: &Path, id: &str) {
    let database = folder.join("opencode.db");
    if !database.is_file() {
        return;
    }
    // OpenCode deletes a session's subagent sessions with it.
    let tree = match opencode_session_tree(&database, id) {
        Ok(tree) => tree,
        Err(error) => return copy.block(error.message),
    };
    for (session, updated) in &tree {
        copy.block_if_active(Some(
            SystemTime::UNIX_EPOCH + Duration::from_millis(*updated),
        ));
        copy.ids.insert(session.clone());
    }
    for session in copy.ids.clone() {
        copy.add_file(
            folder
                .join("storage/session_diff")
                .join(format!("{session}.json")),
        );
    }
    if tree.is_empty() {
        return;
    }
    match folder.parent() {
        Some(data) if folder.ends_with("opencode") => copy.commands.push(NativeCommand {
            program: "opencode",
            arguments: vec!["session".to_owned(), "delete".to_owned(), id.to_owned()],
            variable: "XDG_DATA_HOME",
            folder: data.to_owned(),
        }),
        _ => copy.block("OpenCode's data folder has an unfamiliar name.".to_owned()),
    }
}

fn find_antigravity(copy: &mut NativeCopy, folder: &Path, id: &str) {
    let index = folder.join("conversation_summaries.db");
    let mut family = BTreeSet::from([id.to_owned()]);
    if index.is_file() {
        let rows = match antigravity_conversations(&index) {
            Ok(rows) => rows,
            Err(error) => return copy.block(error.message),
        };
        // Subagent conversations belong to the one that started them.
        loop {
            let known = family.len();
            for row in &rows {
                if family.contains(&row.parent_id) {
                    family.insert(row.id.clone());
                }
            }
            if family.len() == known {
                break;
            }
        }
        if rows.iter().any(|row| family.contains(&row.id)) {
            copy.indexes.push(index);
        }
    }
    copy.ids.extend(family.iter().cloned());
    copy.add_prompts(folder.join("history.jsonl"));
    for conversation in family {
        let presence = folder.join("presence").join(format!("{conversation}.lock"));
        if fs::File::open(&presence).is_ok_and(|file| {
            matches!(
                fs4::FileExt::try_lock(&file),
                Err(fs4::TryLockError::WouldBlock)
            )
        }) {
            copy.block("Antigravity still has this session open. Close it there first.".to_owned());
        }
        let stored = folder.join("conversations");
        let database = stored.join(format!("{conversation}.db"));
        copy.block_if_active(changed(&database));
        copy.add_file(presence);
        copy.add_file(
            folder
                .join("annotations")
                .join(format!("{conversation}.pbtxt")),
        );
        for suffix in ["db-wal", "db-shm", "pb"] {
            copy.add_file(stored.join(format!("{conversation}.{suffix}")));
        }
        copy.add_file(database);
        copy.add_file(folder.join("brain").join(&conversation));
    }
}

fn failed(message: impl Into<String>) -> ContractError {
    ContractError::new(ErrorCode::CapabilityUnavailable, message)
}

/// Deletes exactly what was previewed, or nothing when it changed since.
fn delete(
    previewed: &NativeCopy,
    id: &str,
    roots: &HistoryRoots,
    program: FindProgram<'_>,
) -> Result<()> {
    let copy = find(previewed.harness, id, roots, program);
    if let Some(reason) = copy.blocked() {
        return Err(failed(reason));
    }
    if copy != *previewed {
        return Err(ContractError::new(
            ErrorCode::InvalidInput,
            "The session changed after the preview. Nothing was deleted; preview it again.",
        ));
    }
    for command in &copy.commands {
        let executable = program(command.program)
            .ok_or_else(|| failed(format!("The command {} disappeared", command.program)))?;
        run(command, &executable)?;
    }
    for (path, _) in &copy.prompts {
        remove_prompts(&copy, path)?;
    }
    for index in &copy.indexes {
        delete_antigravity_conversations(index, &copy.ids)?;
    }
    copy.files.iter().try_for_each(|path| remove(path))?;
    let left = find(copy.harness, id, roots, program).items();
    if left.is_empty() {
        return Ok(());
    }
    Err(failed(format!(
        "{} still keeps part of this session: {}",
        agent_name(copy.harness),
        left.join("; ")
    )))
}

fn run(command: &NativeCommand, executable: &Path) -> Result<()> {
    let refused = || {
        failed(format!(
            "{} did not delete the session. Nothing was deleted from Cutokyo.",
            command.program
        ))
    };
    let mut child = Command::new(executable)
        .args(&command.arguments)
        .env(command.variable, &command.folder)
        .current_dir(&command.folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| refused())?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(None) if started.elapsed() < COMMAND_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _killed = child.kill();
                let _reaped = child.wait();
                return Err(refused());
            }
        }
    }
}

/// Rewrites a prompt history without the session's lines. Other sessions append to the
/// same file, so it starts over when the file changed while the copy was prepared.
fn remove_prompts(copy: &NativeCopy, path: &Path) -> Result<()> {
    let io = |_| failed(format!("Cutokyo could not rewrite {}", path.display()));
    regular(path)?;
    for _ in 0..REWRITE_ATTEMPTS {
        let before = fs::read(path).map_err(io)?;
        let kept = lines(&before)
            .filter(|line| !copy.owns_prompt(line))
            .collect::<Vec<_>>()
            .concat();
        let parent = path.parent().unwrap_or(path);
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
        let permissions = fs::metadata(path).map_err(io)?.permissions();
        file.as_file().set_permissions(permissions).map_err(io)?;
        file.write_all(&kept).map_err(io)?;
        file.as_file().sync_all().map_err(io)?;
        if fs::read(path).map_err(io)? == before {
            file.persist(path).map_err(|error| io(error.error))?;
            return Ok(());
        }
    }
    Err(failed(format!(
        "{} keeps changing. Close running sessions, then try again.",
        path.display()
    )))
}

/// Refuses a symbolic link, whose target the session does not own.
fn regular(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(failed(format!(
            "{} is a symbolic link, so it was not deleted",
            path.display()
        ))),
        Ok(metadata) => Ok(Some(metadata)),
        Err(_) => Ok(None),
    }
}

fn remove(path: &Path) -> Result<()> {
    let removed = match regular(path)? {
        None => return Ok(()),
        Some(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Some(_) => fs::remove_file(path),
    };
    removed.map_err(|_| failed(format!("Cutokyo could not delete {}", path.display())))
}

fn native_id(session: &SearchResult) -> &str {
    session.native_resume_id.as_deref().unwrap_or_default()
}

impl Application {
    /// Lists what the agent that recorded a session still keeps of it.
    #[must_use]
    pub fn native_copy(&self, session: &SearchResult, roots: &HistoryRoots) -> NativeCopy {
        find(
            session.harness,
            native_id(session),
            roots,
            &crate::executables::find,
        )
    }
}

impl LocalCore {
    /// Deletes a session from its agent, then from Cutokyo. The agent goes first: if it
    /// fails, the session is still listed here and the deletion can be tried again.
    ///
    /// # Errors
    ///
    /// Returns an error when the session is open, changed since `previewed`, or could not
    /// be deleted.
    pub fn delete_session_everywhere(
        &self,
        session_id: &SessionId,
        previewed: &NativeCopy,
        roots: &HistoryRoots,
    ) -> Result<DeletionReceipt> {
        let session = self
            .session(session_id.as_str())?
            .filter(|session| session.harness == previewed.harness)
            .ok_or_else(|| ContractError::new(ErrorCode::NotFound, "session was not found"))?;
        delete(
            previewed,
            native_id(&session),
            roots,
            &crate::executables::find,
        )?;
        self.delete_session(session_id)
    }
}

#[cfg(test)]
#[path = "native_copy_tests.rs"]
mod tests;
