ALTER TABLE conversations ADD COLUMN peer_delivered_sequence INTEGER NOT NULL DEFAULT 0;
ALTER TABLE conversations ADD COLUMN peer_read_sequence INTEGER NOT NULL DEFAULT 0;
ALTER TABLE conversations ADD COLUMN synced_read_sequence INTEGER NOT NULL DEFAULT 0;
