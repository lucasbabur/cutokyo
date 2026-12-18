-- The app a session was started in: 'terminal' or 't3_code'. NULL means the agent did not
-- say. Unconstrained so a later app needs no table rebuild; the code validates the value.
ALTER TABLE sessions ADD COLUMN opened_in TEXT;

-- Claude Code and Codex already wrote this into their own history, next to who sent each
-- prompt, which earlier versions read wrong for T3 Code. Walk each transcript once more up
-- to where it was read before, as migration 9 did. A walk that migration 9 started and
-- that has not caught up keeps its own end.
UPDATE history_import_sources
SET meta_json = json_object(
        'reread_until', max(byte_offset, coalesce(json_extract(meta_json, '$.reread_until'), 0)),
        'reread_held', json(CASE
            WHEN coalesce(json_extract(meta_json, '$.reread_until'), 0) > byte_offset
                THEN coalesce(json_extract(meta_json, '$.reread_held'), '{}')
            ELSE coalesce(json_extract(meta_json, '$.usage_pending'), '{}') END)),
    byte_offset = 0, tail_hash = NULL, size_bytes = 0
WHERE harness IN ('claude_code', 'codex') AND status IN ('imported', 'in_progress')
  AND byte_offset > 0 AND instr(source_key, '/agent:') = 0
  AND json_extract(meta_json, '$.usage_owner') IS NULL;

-- Antigravity and OpenCode histories are small and reading one again stores nothing twice.
DELETE FROM history_import_sources
WHERE harness IN ('antigravity', 'opencode') AND status = 'imported';
