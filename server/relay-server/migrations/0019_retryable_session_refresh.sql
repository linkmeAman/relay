-- Stop the old server before migrating and starting the new one; never run both versions.
-- Repair forward; going back only with the complete restore of ADR-082.
SET LOCAL lock_timeout = '5s';

ALTER TABLE sessions
    ADD COLUMN successor_id uuid REFERENCES sessions(id) ON DELETE SET NULL,
    ADD COLUMN used_at timestamptz,
    ADD COLUMN replaced_at timestamptz;

CREATE UNIQUE INDEX sessions_successor_id_idx ON sessions (successor_id)
    WHERE successor_id IS NOT NULL;
