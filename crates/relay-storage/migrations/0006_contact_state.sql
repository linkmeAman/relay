ALTER TABLE conversations ADD COLUMN blocked_by_me INTEGER CHECK(blocked_by_me IN (0, 1));
ALTER TABLE conversations ADD COLUMN ended_by_me INTEGER CHECK(ended_by_me IN (0, 1));
ALTER TABLE conversations ADD COLUMN can_block INTEGER CHECK((blocked_by_me IS NULL AND ended_by_me IS NULL AND can_block IS NULL) OR (blocked_by_me IS NOT NULL AND ended_by_me IS NOT NULL AND can_block IN (0, 1) AND can_block IS NOT NULL));
ALTER TABLE conversations ADD COLUMN contact_wanted INTEGER NOT NULL DEFAULT 0 CHECK(contact_wanted >= 0);
ALTER TABLE conversations ADD COLUMN contact_done INTEGER NOT NULL DEFAULT 0 CHECK(contact_done >= 0 AND contact_done <= contact_wanted);
UPDATE conversations SET contact_wanted = 1;
