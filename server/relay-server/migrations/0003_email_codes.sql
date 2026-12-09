-- Six-digit email codes (ADR-031). Forward-only: `email_tokens` stays in the
-- schema but is no longer written; a later migration may drop it.
CREATE TABLE email_codes (
    id         uuid PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id),
    purpose    text NOT NULL CHECK (purpose IN ('verify_email', 'reset_password')),
    code_hash  text NOT NULL,
    attempts   int NOT NULL DEFAULT 0,
    expires_at timestamptz NOT NULL,
    used_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX email_codes_user_purpose_created_idx
    ON email_codes (user_id, purpose, created_at DESC);
