-- Durable account cleanup jobs (ADR-062; BE-040, BE-041), compatible with the running server.
SET LOCAL lock_timeout = '5s';
CREATE TABLE deletion_jobs (
    user_id uuid PRIMARY KEY REFERENCES users(id),
    created_at timestamptz NOT NULL,
    next_attempt_at timestamptz NOT NULL,
    lease_token bigint NOT NULL DEFAULT 0,
    leased_until timestamptz,
    failures int NOT NULL DEFAULT 0,
    finished_at timestamptz
);
CREATE INDEX deletion_jobs_open_idx ON deletion_jobs (next_attempt_at, created_at) WHERE finished_at IS NULL;
