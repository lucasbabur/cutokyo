-- Codex 0.17x tags assistant replies 'unknown' and spells AgentMessage blocks 'Text';
-- earlier imports dropped every reply. Forget the Codex cursors so the next import
-- rescans each rollout; observation IDs are stable, so nothing already imported doubles.
DELETE FROM history_import_sources WHERE harness = 'codex';
