ALTER TABLE conversations ADD COLUMN last_read_sequence INTEGER NOT NULL DEFAULT 0;
UPDATE conversations SET last_read_sequence = last_sequence;
CREATE INDEX pending_sends_conversation_created ON pending_sends(conversation_id, created_at);
