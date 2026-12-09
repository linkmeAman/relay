CREATE TABLE conversations (id TEXT PRIMARY KEY, peer_user_id TEXT NOT NULL, peer_handle TEXT NOT NULL, last_sequence INTEGER NOT NULL, last_activity TEXT NOT NULL);
CREATE TABLE messages (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id), sender_id TEXT NOT NULL, client_message_id TEXT NOT NULL, sequence_number INTEGER NOT NULL, body BLOB NOT NULL, created_at TEXT NOT NULL, parked INTEGER NOT NULL, UNIQUE(conversation_id, sequence_number), UNIQUE(sender_id, client_message_id));
CREATE TABLE pending_sends (client_message_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, body BLOB NOT NULL, created_at TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT, status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending', 'failed')));
CREATE TABLE sync_state (id INTEGER PRIMARY KEY CHECK(id = 1), event_cursor INTEGER NOT NULL);
INSERT INTO sync_state (id, event_cursor) VALUES (1, 0);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
