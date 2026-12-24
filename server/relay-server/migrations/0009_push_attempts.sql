-- Durable per-device push attempts and their switch (ADR-059; BE-017, BE-018, BE-038, BE-040,
-- BE-041, BE-042, ARC-022). Forward-only and additive: N-1 servers name their columns, so they
-- neither see nor need anything below. Attempt IDs are UUIDv7 generated in Rust.

-- Registration number of the device's push address; an attempt keeps the number it was made for.
ALTER TABLE devices
    ADD COLUMN push_generation bigint NOT NULL DEFAULT 0 CHECK (push_generation >= 0);

-- One row for the whole server. `started_at` is the first switch-on, from the database clock:
-- only events created at or after it are eligible, and switching off and on again keeps it.
CREATE TABLE push_delivery_control (
    singleton  boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    started_at timestamptz,
    enabled    boolean NOT NULL DEFAULT false,
    CONSTRAINT push_delivery_control_enabled_has_start
        CHECK (NOT enabled OR started_at IS NOT NULL)
);

INSERT INTO push_delivery_control DEFAULT VALUES;

-- No foreign keys: this is delivery bookkeeping, like `message_id` in `user_events`. A foreign
-- key would lock the user, device and conversation rows on every insert and could invert the lock
-- order with a sign-out or password reset. The decision before each request rechecks the device.
CREATE TABLE push_attempts (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL,
    device_id       uuid NOT NULL,
    push_generation bigint NOT NULL CHECK (push_generation >= 0),
    kind            text NOT NULL CHECK (kind = 'message'),
    conversation_id uuid NOT NULL,
    event_seq       bigint NOT NULL CHECK (event_seq > 0),
    message_seq     bigint NOT NULL CHECK (message_seq > 0),
    state           text NOT NULL DEFAULT 'waiting'
                    CHECK (state IN ('waiting', 'sending', 'accepted',
                                     'skipped', 'failed', 'replaced')),
    reason          text
                    CHECK (reason IN ('device_inactive', 'address_changed', 'already_read',
                                      'expired', 'replaced', 'rejected', 'address_gone',
                                      'wrong_project')),
    attempts        int NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt    timestamptz NOT NULL DEFAULT now(),
    claim_number    bigint NOT NULL DEFAULT 0 CHECK (claim_number >= 0),
    claim_until     timestamptz,
    expires_at      timestamptz NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    finalized_at    timestamptz,
    CONSTRAINT push_attempts_reason_by_state
        CHECK ((state IN ('skipped', 'failed', 'replaced')) = (reason IS NOT NULL)),
    CONSTRAINT push_attempts_claim_by_state
        CHECK ((state = 'sending') = (claim_until IS NOT NULL)),
    CONSTRAINT push_attempts_final_by_state
        CHECK ((state IN ('accepted', 'skipped', 'failed', 'replaced'))
               = (finalized_at IS NOT NULL))
);

-- At most one waiting attempt per device, kind and conversation; a newer message merges into it.
CREATE UNIQUE INDEX push_attempts_waiting_key
    ON push_attempts (device_id, kind, conversation_id) WHERE state = 'waiting';

-- Due work, expired claims, and final rows for the seven-day retention.
CREATE INDEX push_attempts_due
    ON push_attempts (next_attempt, id) WHERE state = 'waiting';

CREATE INDEX push_attempts_expired_claim
    ON push_attempts (claim_until, id) WHERE state = 'sending';

CREATE INDEX push_attempts_retention
    ON push_attempts (finalized_at, id) WHERE finalized_at IS NOT NULL;
