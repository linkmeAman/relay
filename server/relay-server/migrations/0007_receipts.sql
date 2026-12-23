-- Receipt cursor and event actor schema (ADR-053; BE-023, BE-024, BE-040, BE-041, BE-042).
-- Forward-only, metadata-only additions compatible with N-1 servers (PR2a, readers only).

ALTER TABLE conversation_members
    ADD COLUMN last_delivered_sequence bigint NOT NULL DEFAULT 0;

ALTER TABLE user_events
    ADD COLUMN actor_id uuid;

ALTER TABLE user_event_counters
    ADD COLUMN pruned_before_seq bigint NOT NULL DEFAULT 0;
