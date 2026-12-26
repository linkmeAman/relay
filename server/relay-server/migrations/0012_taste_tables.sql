-- Taste storage (ADR-064, ADR-065, ADR-066; BE-041, SEC-034).
SET LOCAL lock_timeout = '5s';
CREATE TABLE taste_adult_answers (
    user_id uuid PRIMARY KEY REFERENCES users(id),
    answer text NOT NULL CHECK (answer IN ('confirmed', 'refused')),
    answered_at timestamptz NOT NULL
);

CREATE TABLE taste_memberships (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users(id) CONSTRAINT taste_memberships_adult_answer_fkey REFERENCES taste_adult_answers(user_id),
    nickname text NOT NULL,
    city text NOT NULL,
    language text NOT NULL,
    intent text NOT NULL,
    humour_tags text[] NOT NULL CHECK (cardinality(humour_tags) <= 3),
    consent_version text NOT NULL,
    consented_at timestamptz NOT NULL,
    introductions_enabled boolean NOT NULL,
    paused boolean NOT NULL,
    generation bigint NOT NULL CHECK (generation >= 0),
    joined_at timestamptz NOT NULL,
    left_at timestamptz,
    UNIQUE (id, user_id),
    CONSTRAINT taste_memberships_left_at_check CHECK (left_at IS NULL OR left_at >= joined_at)
);
CREATE UNIQUE INDEX taste_memberships_open_user ON taste_memberships (user_id) WHERE left_at IS NULL;

CREATE TABLE taste_cards (
    id uuid PRIMARY KEY,
    position integer NOT NULL UNIQUE CHECK (position > 0),
    language text NOT NULL,
    description text NOT NULL,
    picture_hash bytea NOT NULL,
    rights_record text NOT NULL,
    withdrawn_at timestamptz
);

CREATE TABLE taste_answers (
    membership_id uuid NOT NULL REFERENCES taste_memberships(id) ON DELETE CASCADE,
    card_id uuid NOT NULL REFERENCES taste_cards(id),
    answer text NOT NULL CONSTRAINT taste_answers_answer_check CHECK (answer IN ('like', 'pass', 'skip', 'none')),
    tone text,
    answered_at timestamptz NOT NULL,
    PRIMARY KEY (membership_id, card_id),
    CONSTRAINT taste_answers_tone_check CHECK (tone IS NULL OR answer = 'like')
);

CREATE TABLE taste_answer_revisions (
    membership_id uuid NOT NULL REFERENCES taste_memberships(id) ON DELETE CASCADE,
    card_id uuid NOT NULL REFERENCES taste_cards(id),
    device_id uuid NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    revision bigint NOT NULL CHECK (revision >= 0),
    PRIMARY KEY (membership_id, card_id, device_id),
    CONSTRAINT taste_answer_revisions_answer_fkey FOREIGN KEY (membership_id, card_id) REFERENCES taste_answers(membership_id, card_id) ON DELETE CASCADE
);

CREATE TABLE taste_rounds (
    number bigint PRIMARY KEY CHECK (number > 0),
    seed numeric(20, 0) NOT NULL CHECK (seed >= 0 AND seed <= 18446744073709551615),
    engine_version text NOT NULL,
    trial boolean NOT NULL,
    state text NOT NULL CHECK (state IN ('reserved', 'completed')),
    lease_owner uuid,
    lease_until timestamptz,
    fence bigint NOT NULL CHECK (fence >= 0),
    created_at timestamptz NOT NULL,
    completed_at timestamptz,
    closes_at timestamptz NOT NULL,
    CONSTRAINT taste_rounds_lease_check CHECK ((lease_owner IS NULL) = (lease_until IS NULL)),
    CONSTRAINT taste_rounds_completed_check CHECK ((state = 'completed') = (completed_at IS NOT NULL))
);

CREATE UNIQUE INDEX taste_rounds_one_reserved ON taste_rounds ((true)) WHERE state = 'reserved';

-- Each snapshot row belongs to one period so its data can be removed independently.
CREATE TABLE taste_round_snapshot (
    round_number bigint NOT NULL REFERENCES taste_rounds(number) ON DELETE CASCADE,
    membership_id uuid NOT NULL REFERENCES taste_memberships(id) ON DELETE CASCADE,
    generation bigint NOT NULL CHECK (generation >= 0),
    snapshot jsonb NOT NULL,
    PRIMARY KEY (round_number, membership_id)
);
CREATE TABLE taste_waits (
    membership_id uuid PRIMARY KEY REFERENCES taste_memberships(id) ON DELETE CASCADE,
    rounds bigint NOT NULL CHECK (rounds >= 0)
);

CREATE TABLE taste_introductions (
    id uuid PRIMARY KEY,
    round_number bigint CONSTRAINT taste_introductions_round_number_fkey REFERENCES taste_rounds(number) ON DELETE SET NULL,
    user_a uuid NOT NULL REFERENCES users(id),
    user_b uuid NOT NULL REFERENCES users(id),
    membership_a uuid,
    membership_b uuid,
    created_at timestamptz NOT NULL,
    closes_at timestamptz NOT NULL,
    CONSTRAINT taste_introductions_users_check CHECK (user_a < user_b),
    CONSTRAINT taste_introductions_membership_a_fkey FOREIGN KEY (membership_a, user_a) REFERENCES taste_memberships(id, user_id) ON DELETE SET NULL (membership_a),
    CONSTRAINT taste_introductions_membership_b_fkey FOREIGN KEY (membership_b, user_b) REFERENCES taste_memberships(id, user_id) ON DELETE SET NULL (membership_b),
    UNIQUE (id, round_number),
    UNIQUE (id, user_a, user_b),
    CONSTRAINT taste_introductions_closes_at_check CHECK (closes_at = created_at + interval '144 hours')
);
CREATE UNIQUE INDEX taste_introductions_pair ON taste_introductions (user_a, user_b)
    WHERE membership_a IS NOT NULL AND membership_b IS NOT NULL;
CREATE TABLE taste_introduction_sides (
    introduction_id uuid NOT NULL,
    round_number bigint NOT NULL,
    membership_id uuid NOT NULL,
    user_id uuid NOT NULL,
    other_user_id uuid NOT NULL,
    other_nickname text NOT NULL,
    reply text CHECK (reply IN ('interested', 'not_now')),
    PRIMARY KEY (introduction_id, user_id),
    UNIQUE (round_number, user_id),
    UNIQUE (introduction_id, membership_id),
    CONSTRAINT taste_sides_round_fkey FOREIGN KEY (introduction_id, round_number) REFERENCES taste_introductions(id, round_number) ON DELETE CASCADE,
    CONSTRAINT taste_sides_membership_fkey FOREIGN KEY (membership_id, user_id) REFERENCES taste_memberships(id, user_id) ON DELETE CASCADE,
    pair_a uuid GENERATED ALWAYS AS (LEAST(user_id, other_user_id)) STORED,
    pair_b uuid GENERATED ALWAYS AS (GREATEST(user_id, other_user_id)) STORED,
    CONSTRAINT taste_introduction_sides_users_check CHECK (user_id <> other_user_id),
    CONSTRAINT taste_sides_pair_fkey FOREIGN KEY (introduction_id, pair_a, pair_b) REFERENCES taste_introductions(id, user_a, user_b) ON DELETE CASCADE
);

CREATE TABLE taste_introduction_scores (
    introduction_id uuid PRIMARY KEY REFERENCES taste_introductions(id) ON DELETE CASCADE,
    membership_a uuid NOT NULL,
    membership_b uuid NOT NULL,
    trial_group text NOT NULL CHECK (trial_group IN ('taste', 'random')),
    score bigint NOT NULL,
    CONSTRAINT taste_scores_side_a_fkey FOREIGN KEY (introduction_id, membership_a) REFERENCES taste_introduction_sides(introduction_id, membership_id) ON DELETE CASCADE,
    CONSTRAINT taste_scores_side_b_fkey FOREIGN KEY (introduction_id, membership_b) REFERENCES taste_introduction_sides(introduction_id, membership_id) ON DELETE CASCADE,
    CONSTRAINT taste_introduction_scores_memberships_check CHECK (membership_a <> membership_b)
);
CREATE TABLE taste_introduction_likes (
    introduction_id uuid NOT NULL REFERENCES taste_introductions(id) ON DELETE CASCADE,
    position smallint NOT NULL CHECK (position BETWEEN 1 AND 3),
    card_id uuid NOT NULL REFERENCES taste_cards(id),
    PRIMARY KEY (introduction_id, position),
    UNIQUE (introduction_id, card_id)
);
CREATE TABLE taste_matches (
    user_a uuid NOT NULL REFERENCES users(id),
    user_b uuid NOT NULL REFERENCES users(id),
    conversation_id uuid NOT NULL UNIQUE REFERENCES conversations(id),
    created_at timestamptz NOT NULL,
    PRIMARY KEY (user_a, user_b),
    CONSTRAINT taste_matches_users_check CHECK (user_a < user_b)
);
CREATE INDEX taste_answer_revisions_device ON taste_answer_revisions (device_id);
CREATE INDEX taste_introductions_user_a ON taste_introductions (user_a);
CREATE INDEX taste_round_snapshot_membership ON taste_round_snapshot (membership_id);
CREATE INDEX taste_introduction_sides_membership ON taste_introduction_sides (membership_id);
CREATE INDEX taste_introductions_user_b ON taste_introductions (user_b);
CREATE INDEX taste_introductions_membership_a ON taste_introductions (membership_a);
CREATE INDEX taste_introductions_membership_b ON taste_introductions (membership_b);
