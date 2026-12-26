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
