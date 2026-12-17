-- Who wrote a user-role message. Agents file automatic messages (finished background
-- tasks, compaction summaries) and scripted prompts under the same role as the ones a
-- person typed. NULL means the agent did not say.
ALTER TABLE messages ADD COLUMN author TEXT
    CHECK (author IN ('person', 'program', 'harness'));

-- Lines Claude inserted itself, such as a skill's text. The history import skips them.
UPDATE messages SET author = 'harness'
WHERE role = 'user' AND EXISTS (
    SELECT 1 FROM raw_observations AS raw
    WHERE raw.observation_id = messages.winning_observation_id
      AND json_extract(raw.payload_json, '$.native_payload.isMeta') = 1);

-- Claude Code and Codex already wrote this, and when each Claude turn ended, into their
-- own history. Walk each session's transcript once more from the start, up to where it
-- was read before (`reread_until`), keeping only those facts: everything else is already
-- stored. `reread_held` is the usage the last import was still holding back.
-- Subagent transcripts carry neither fact.
UPDATE history_import_sources
SET meta_json = json_object(
        'reread_until', byte_offset,
        'reread_held', json(coalesce(json_extract(meta_json, '$.usage_pending'), '{}'))),
    byte_offset = 0, tail_hash = NULL, size_bytes = 0
WHERE harness IN ('claude_code', 'codex') AND status IN ('imported', 'in_progress')
  AND byte_offset > 0 AND instr(source_key, '/agent:') = 0
  AND json_extract(meta_json, '$.usage_owner') IS NULL;
