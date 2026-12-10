-- Codex 0.17x tags assistant replies 'unknown' and spells AgentMessage blocks 'Text';
-- earlier imports dropped every reply. OpenCode 1.19 sessions were imported as message
-- text only. Forget both cursors so the next import rescans them. The parsers' new
-- versions give rescanned raw observations new IDs, so raw storage for these two
-- harnesses grows once; messages, tool calls and usage are keyed by native IDs and
-- do not double.
DELETE FROM history_import_sources WHERE harness IN ('codex', 'opencode');
