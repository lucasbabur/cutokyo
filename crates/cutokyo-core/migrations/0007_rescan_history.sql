-- Codex 0.17x tags assistant replies 'unknown' and spells AgentMessage blocks 'Text';
-- earlier imports dropped every reply. OpenCode 1.19 sessions were imported as message
-- text only. Forget both cursors so the next import rescans them; observation IDs are
-- stable, so nothing already imported doubles.
DELETE FROM history_import_sources WHERE harness IN ('codex', 'opencode');
