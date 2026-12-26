-- Taste card pictures (ADR-066; BE-041).
-- No foreign key from taste_cards(picture_hash) because taste_cards was created in 0012
-- and may already hold rows without matching taste_pictures rows.
-- The matching-cards import keeps them together by inserting taste_pictures before inserting
-- or updating taste_cards within one transaction under the shared eligibility barrier, and
-- by never deleting cards or removing pictures referenced by existing cards.
SET LOCAL lock_timeout = '5s';

CREATE TABLE taste_pictures (
    hash bytea PRIMARY KEY CHECK (octet_length(hash) = 32),
    media_type text NOT NULL CHECK (media_type IN ('image/webp', 'image/jpeg')),
    bytes bytea NOT NULL CHECK (octet_length(bytes) BETWEEN 1 AND 307200)
);
