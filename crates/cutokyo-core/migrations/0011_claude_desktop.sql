-- `sessions.opened_in` can now also be 'claude_desktop'. Claude Code already wrote the app
-- and who sent each prompt into its own history, but earlier versions called everything
-- typed in the Claude desktop app a program's. Walk each transcript once more up to where
-- it was read before, as migration 10 did. A walk that an earlier migration started and
-- that has not caught up keeps its own end.
UPDATE history_import_sources
SET meta_json = json_object(
        'reread_until', max(byte_offset, coalesce(json_extract(meta_json, '$.reread_until'), 0)),
        'reread_held', json(CASE
            WHEN coalesce(json_extract(meta_json, '$.reread_until'), 0) > byte_offset
                THEN coalesce(json_extract(meta_json, '$.reread_held'), '{}')
            ELSE coalesce(json_extract(meta_json, '$.usage_pending'), '{}') END)),
    byte_offset = 0, tail_hash = NULL, size_bytes = 0
WHERE harness = 'claude_code' AND status IN ('imported', 'in_progress')
  AND byte_offset > 0 AND instr(source_key, '/agent:') = 0
  AND json_extract(meta_json, '$.usage_owner') IS NULL;
