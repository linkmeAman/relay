-- Historical client schema user_version 9 (0001_init.sql to 0009_can_report.sql as released in v0.3.0), with data (CE-026, REL-029).
CREATE TABLE conversations (id TEXT PRIMARY KEY, peer_user_id TEXT NOT NULL, peer_handle TEXT NOT NULL, last_sequence INTEGER NOT NULL, last_activity TEXT NOT NULL);
CREATE TABLE messages (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id), sender_id TEXT NOT NULL, client_message_id TEXT NOT NULL, sequence_number INTEGER NOT NULL, body BLOB NOT NULL, created_at TEXT NOT NULL, parked INTEGER NOT NULL, UNIQUE(conversation_id, sequence_number), UNIQUE(sender_id, client_message_id));
CREATE TABLE pending_sends (client_message_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, body BLOB NOT NULL, created_at TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT, status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending', 'failed')));
CREATE TABLE sync_state (id INTEGER PRIMARY KEY CHECK(id = 1), event_cursor INTEGER NOT NULL);
INSERT INTO sync_state (id, event_cursor) VALUES (1, 0);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
UPDATE sync_state SET event_cursor = 9 WHERE id = 1;
INSERT INTO conversations VALUES ('00000000-0000-0000-0000-00000000000c', '00000000-0000-0000-0000-0000000000b0', 'bob', 3, '2026-12-01T10:00:03Z');
INSERT INTO conversations VALUES ('00000000-0000-0000-0000-00000000000d', '00000000-0000-0000-0000-0000000000d0', 'dan', 0, '2026-11-01T00:00:00Z');
INSERT INTO messages VALUES ('00000000-0000-0000-0000-000000000101', '00000000-0000-0000-0000-00000000000c', '00000000-0000-0000-0000-0000000000b0', '00000000-0000-0000-0000-000000000201', 1, X'6869', '2026-12-01T10:00:01Z', 0);
INSERT INTO messages VALUES ('00000000-0000-0000-0000-000000000102', '00000000-0000-0000-0000-00000000000c', '00000000-0000-0000-0000-0000000000a0', '00000000-0000-0000-0000-000000000202', 2, X'796f', '2026-12-01T10:00:02Z', 0);
INSERT INTO messages VALUES ('00000000-0000-0000-0000-000000000103', '00000000-0000-0000-0000-00000000000c', '00000000-0000-0000-0000-0000000000b0', '00000000-0000-0000-0000-000000000203', 3, X'', '2026-12-01T10:00:03Z', 1);
INSERT INTO pending_sends VALUES ('00000000-0000-0000-0000-000000000301', '00000000-0000-0000-0000-00000000000c', X'6669727374', '000000000000000000001764583204000000000', 0, NULL, 'pending');
INSERT INTO pending_sends VALUES ('00000000-0000-0000-0000-000000000302', '00000000-0000-0000-0000-00000000000c', X'7365636f6e64', '000000000000000000001764583205000000000', 3, 'forbidden', 'failed');
INSERT INTO pending_sends VALUES ('00000000-0000-0000-0000-000000000303', '00000000-0000-0000-0000-00000000000d', X'7468697264', '000000000000000000001764583206000000000', 1, NULL, 'pending');
ALTER TABLE conversations ADD COLUMN last_read_sequence INTEGER NOT NULL DEFAULT 0;
UPDATE conversations SET last_read_sequence = last_sequence;
CREATE INDEX pending_sends_conversation_created ON pending_sends(conversation_id, created_at);
UPDATE conversations SET last_read_sequence = 2 WHERE id = '00000000-0000-0000-0000-00000000000c';
ALTER TABLE conversations ADD COLUMN peer_delivered_sequence INTEGER NOT NULL DEFAULT 0;
ALTER TABLE conversations ADD COLUMN peer_read_sequence INTEGER NOT NULL DEFAULT 0;
ALTER TABLE conversations ADD COLUMN synced_read_sequence INTEGER NOT NULL DEFAULT 0;
UPDATE conversations SET synced_read_sequence = 1, peer_delivered_sequence = 3, peer_read_sequence = 2 WHERE id = '00000000-0000-0000-0000-00000000000c';
INSERT INTO settings VALUES ('receipts_applied', '9');
INSERT INTO settings VALUES ('read_intent:00000000-0000-0000-0000-00000000000c', '2');

CREATE TABLE drafts (conversation_id TEXT PRIMARY KEY, session_id TEXT NOT NULL, body BLOB NOT NULL, send_id TEXT NOT NULL);
INSERT INTO drafts VALUES ('00000000-0000-0000-0000-00000000000c', '00000000-0000-0000-0000-00000000000d', X'6869', '00000000-0000-0000-0000-000000000401');
ALTER TABLE conversations ADD COLUMN created_at TEXT;
UPDATE conversations SET created_at = '2026-05-03T08:00:00Z' WHERE id = '00000000-0000-0000-0000-00000000000c';
ALTER TABLE conversations ADD COLUMN blocked_by_me INTEGER CHECK(blocked_by_me IN (0, 1));
ALTER TABLE conversations ADD COLUMN ended_by_me INTEGER CHECK(ended_by_me IN (0, 1));
ALTER TABLE conversations ADD COLUMN can_block INTEGER CHECK((blocked_by_me IS NULL AND ended_by_me IS NULL AND can_block IS NULL) OR (blocked_by_me IS NOT NULL AND ended_by_me IS NOT NULL AND can_block IN (0, 1) AND can_block IS NOT NULL));
ALTER TABLE conversations ADD COLUMN contact_wanted INTEGER NOT NULL DEFAULT 0 CHECK(contact_wanted >= 0);
ALTER TABLE conversations ADD COLUMN contact_done INTEGER NOT NULL DEFAULT 0 CHECK(contact_done >= 0 AND contact_done <= contact_wanted);
UPDATE conversations SET contact_wanted = 1;
-- An older app rejects this newer schema and leaves the database in place.
CREATE TABLE deleted_authors (conversation_id TEXT NOT NULL, actor_id TEXT NOT NULL, PRIMARY KEY (conversation_id, actor_id));
CREATE TABLE taste_membership (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    session_id TEXT NOT NULL,
    membership_id TEXT NOT NULL
);
CREATE TABLE taste_cards (
    membership_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    card TEXT NOT NULL,
    PRIMARY KEY (membership_id, card_id)
);
CREATE TABLE taste_answers (
    membership_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    answer TEXT NOT NULL,
    tone TEXT,
    revision INTEGER NOT NULL CHECK (revision > 0),
    sent_revision INTEGER NOT NULL DEFAULT 0 CHECK (sent_revision >= 0 AND sent_revision <= revision),
    PRIMARY KEY (membership_id, card_id)
);
CREATE TABLE taste_pictures (
    membership_id TEXT NOT NULL,
    hash TEXT NOT NULL,
    bytes BLOB NOT NULL,
    size INTEGER NOT NULL CHECK (size = length(bytes)),
    last_use INTEGER NOT NULL,
    PRIMARY KEY (membership_id, hash)
);
ALTER TABLE conversations ADD COLUMN can_report INTEGER NOT NULL DEFAULT 0 CHECK(can_report IN (0, 1));
UPDATE conversations SET blocked_by_me = 0, ended_by_me = 1, can_block = 1, can_report = 1 WHERE id = '00000000-0000-0000-0000-00000000000c';
UPDATE conversations SET blocked_by_me = 1, ended_by_me = 0, can_block = 0, can_report = 1 WHERE id = '00000000-0000-0000-0000-00000000000d';
INSERT INTO deleted_authors VALUES ('00000000-0000-0000-0000-00000000000d', '00000000-0000-0000-0000-0000000000d0');
INSERT INTO taste_membership VALUES (1, '00000000-0000-0000-0000-00000000000d', 'membership');
INSERT INTO taste_cards VALUES ('membership', 'card', 1, 'payload');
INSERT INTO taste_answers VALUES ('membership', 'card', 'like', NULL, 2, 1);
INSERT INTO taste_pictures VALUES ('membership', 'hash', X'0102', 2, 1);
