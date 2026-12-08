-- Identity schema (CONTEXT §5, doc 03 §4, ADR-022, ADR-023).
-- Entity IDs are UUIDv7 generated in Rust (BE-038); no DB-side UUID defaults.

CREATE TABLE users (
    id                uuid PRIMARY KEY,
    handle            text NOT NULL UNIQUE CHECK (handle ~ '^[a-z0-9_]{3,32}$'),
    email             text NOT NULL,
    email_verified_at timestamptz,
    password_hash     text NOT NULL,
    created_at        timestamptz NOT NULL DEFAULT now(),
    deleted_at        timestamptz
);

CREATE UNIQUE INDEX users_email_lower_uidx ON users (lower(email));

CREATE TABLE devices (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL REFERENCES users(id),
    platform        text NOT NULL CHECK (platform IN ('android', 'ios')),
    name            text,
    push_provider   text,
    push_token      text,
    acked_event_seq bigint NOT NULL DEFAULT 0,
    created_at      timestamptz NOT NULL DEFAULT now(),
    last_seen_at    timestamptz,
    revoked_at      timestamptz
);

CREATE TABLE sessions (
    id                 uuid PRIMARY KEY,
    device_id          uuid NOT NULL REFERENCES devices(id),
    family_id          uuid NOT NULL,
    refresh_token_hash bytea NOT NULL UNIQUE,
    expires_at         timestamptz NOT NULL,
    rotated_at         timestamptz,
    revoked_at         timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX sessions_family_id_idx ON sessions (family_id);

CREATE TABLE email_tokens (
    id         uuid PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id),
    purpose    text NOT NULL CHECK (purpose IN ('verify_email', 'reset_password')),
    token_hash bytea NOT NULL UNIQUE,
    expires_at timestamptz NOT NULL,
    used_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
