-- Chat report IDs, participants, conversation, reason and handling times (ADR-072).
-- No message content or free text is stored. Conversations and user tombstones are kept.
SET LOCAL lock_timeout = '5s';

CREATE TABLE chat_reports (
    id uuid PRIMARY KEY,
    reporter uuid NOT NULL REFERENCES users(id),
    reported uuid NOT NULL REFERENCES users(id),
    conversation_id uuid NOT NULL REFERENCES conversations(id),
    reason text NOT NULL CHECK (reason IN ('spam', 'harassment', 'underage', 'sexual', 'threat', 'other')),
    created_at timestamptz NOT NULL DEFAULT now(),
    handled_at timestamptz,
    CONSTRAINT chat_reports_distinct_users CHECK (reporter <> reported)
);

CREATE UNIQUE INDEX chat_reports_unhandled_pair_idx ON chat_reports (reporter, conversation_id) WHERE handled_at IS NULL;
CREATE INDEX chat_reports_unhandled_idx ON chat_reports (created_at, id) WHERE handled_at IS NULL;
