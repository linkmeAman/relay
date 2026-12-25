-- Contact stops (ADR-063; ARC-022, BE-040, BE-041, BE-042). Forward-only and additive:
-- N-1 servers neither see nor need this table. Any row stops sends, new chats, packs and
-- introductions in both directions. Frozen positions snapshot the creator's marks.

CREATE TABLE contact_stops (
    from_user                 uuid NOT NULL REFERENCES users(id),
    to_user                   uuid NOT NULL REFERENCES users(id),
    reason                    text NOT NULL CHECK (reason IN ('block', 'ended')),
    frozen_delivered_sequence bigint CHECK (frozen_delivered_sequence >= 0),
    frozen_read_sequence      bigint CHECK (frozen_read_sequence >= 0),
    created_at                timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (from_user, to_user, reason),
    CONSTRAINT contact_stops_distinct_users CHECK (from_user <> to_user),
    CONSTRAINT contact_stops_frozen_together CHECK (
        (frozen_delivered_sequence IS NULL) = (frozen_read_sequence IS NULL)
    )
);

-- Reverse-direction lookup so any row stops both directions without scanning.
CREATE INDEX contact_stops_to_user_idx ON contact_stops (to_user, from_user, reason);
