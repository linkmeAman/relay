-- Introduction reports (ADR-069; BE-040, BE-041, BE-042).
-- Safety evidence only: this table deliberately does NOT store nicknames, taste answers,
-- or any free text. It has no foreign key to taste_introductions so a report outlives the
-- introduction, the membership period, and both people's Memes data.
SET LOCAL lock_timeout = '5s';

CREATE TABLE taste_reports (
    id              uuid PRIMARY KEY,
    reporter        uuid NOT NULL REFERENCES users(id),
    reported        uuid NOT NULL REFERENCES users(id),
    introduction_id uuid NOT NULL,
    reason          text NOT NULL CHECK (
                        reason IN ('spam', 'harassment', 'underage', 'sexual', 'threat', 'other')
                    ),
    created_at      timestamptz NOT NULL DEFAULT now(),
    handled_at      timestamptz,
    UNIQUE (introduction_id, reporter),
    CONSTRAINT taste_reports_distinct_users CHECK (reporter <> reported)
);

CREATE INDEX taste_reports_unhandled_idx
    ON taste_reports (created_at, id)
    WHERE handled_at IS NULL;
