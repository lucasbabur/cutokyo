-- Antigravity becomes a supported harness. SQLite cannot change a CHECK constraint
-- in place, so raw_observations is rebuilt with SQLite's documented table rebuild.
-- The runner applies this migration with foreign keys off, so dropping the old
-- table does not cascade into the projections that reference it. Every observation
-- keeps its ID, so those references stay valid.
CREATE TABLE raw_observations_next (
    observation_id TEXT PRIMARY KEY NOT NULL,
    projected_session_id TEXT NOT NULL,
    harness TEXT NOT NULL CHECK (harness IN ('claude_code', 'codex', 'opencode', 'antigravity')),
    observed_at TEXT NOT NULL,
    observed_at_epoch INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    channel TEXT NOT NULL,
    source_priority INTEGER NOT NULL CHECK (source_priority BETWEEN 1 AND 10),
    captured_at TEXT NOT NULL,
    captured_at_epoch INTEGER NOT NULL,
    native_event_id TEXT,
    native_resume_id TEXT,
    native_session_key TEXT NOT NULL,
    native_sequence INTEGER,
    parser_version TEXT NOT NULL,
    confidence TEXT NOT NULL,
    coverage_json TEXT NOT NULL CHECK (json_valid(coverage_json)),
    inserted_at_epoch INTEGER NOT NULL
) STRICT;

INSERT INTO raw_observations_next SELECT * FROM raw_observations;
DROP TABLE raw_observations;
ALTER TABLE raw_observations_next RENAME TO raw_observations;

CREATE INDEX raw_observations_session_idx
    ON raw_observations(projected_session_id, observed_at_epoch);
CREATE INDEX raw_observations_capture_idx
    ON raw_observations(captured_at_epoch);

-- One winner per projected fact. Replacing it must not scan every losing row.
CREATE INDEX projection_sources_winner_idx
    ON projection_sources(projection_kind, projection_key) WHERE selected = 1;
