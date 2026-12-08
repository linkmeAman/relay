-- Chat schema (doc 03 §4, CONTEXT §14, ADR-022; BE-001, BE-007, BE-012, BE-038, BE-041).
-- Entity IDs are UUIDv7 generated in Rust; the outbox work-row ID is bigserial.

CREATE TABLE conversations (
    id         uuid PRIMARY KEY,
    kind       text NOT NULL CHECK (kind IN ('direct')),
    direct_key text UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (kind <> 'direct' OR direct_key IS NOT NULL)
);

CREATE TABLE conversation_counters (
    conversation_id uuid PRIMARY KEY REFERENCES conversations(id),
    last_sequence   bigint NOT NULL DEFAULT 0
);

CREATE TABLE conversation_members (
    conversation_id    uuid NOT NULL REFERENCES conversations(id),
    user_id            uuid NOT NULL REFERENCES users(id),
    last_read_sequence bigint NOT NULL DEFAULT 0,
    joined_at          timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (conversation_id, user_id)
);

CREATE TABLE messages (
    id                uuid PRIMARY KEY,
    conversation_id   uuid NOT NULL REFERENCES conversations(id),
    sequence_number   bigint NOT NULL,
    sender_id         uuid NOT NULL REFERENCES users(id),
    sender_device_id  uuid NOT NULL REFERENCES devices(id),
    client_message_id uuid NOT NULL,
    content_type      text NOT NULL,
    body              bytea,
    created_at        timestamptz NOT NULL DEFAULT now(),
    parked_at         timestamptz,
    parked_by         uuid REFERENCES users(id),
    UNIQUE (conversation_id, sequence_number),
    UNIQUE (sender_id, client_message_id)
);

CREATE TABLE user_event_counters (
    user_id        uuid PRIMARY KEY REFERENCES users(id),
    last_event_seq bigint NOT NULL DEFAULT 0
);

CREATE TABLE user_events (
    user_id         uuid NOT NULL REFERENCES users(id),
    event_seq       bigint NOT NULL,
    event_type      text NOT NULL,
    conversation_id uuid,
    message_id      uuid,
    sequence_number bigint,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, event_seq)
);

CREATE TABLE outbox_events (
    id           bigserial PRIMARY KEY,
    topic        text NOT NULL CHECK (topic IN ('wake', 'push')),
    user_id      uuid NOT NULL,
    payload      jsonb NOT NULL,
    attempts     int NOT NULL DEFAULT 0,
    next_attempt timestamptz NOT NULL DEFAULT now(),
    published_at timestamptz,
    dead         boolean NOT NULL DEFAULT false
);

CREATE INDEX outbox_pending ON outbox_events (next_attempt)
    WHERE published_at IS NULL AND NOT dead;
