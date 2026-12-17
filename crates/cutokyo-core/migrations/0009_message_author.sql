-- Who wrote a user-role message. Agents file automatic messages (finished background
-- tasks, compaction summaries) and scripted prompts under the same role as the ones a
-- person typed. NULL means the agent did not say.
ALTER TABLE messages ADD COLUMN author TEXT
    CHECK (author IN ('person', 'program', 'harness'));

-- Claude Code and Codex already wrote this, and when each Claude turn ended, into their
-- own history. Forget the cursors so the next import reads it again. Observations
-- already stored keep their IDs, so only the new facts are added.
DELETE FROM history_import_sources WHERE harness IN ('claude_code', 'codex');
