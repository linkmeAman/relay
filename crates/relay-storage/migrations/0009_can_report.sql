ALTER TABLE conversations ADD COLUMN can_report INTEGER NOT NULL DEFAULT 0 CHECK(can_report IN (0, 1));
