-- Partial index for dead-letter outbox row count reconciliation (BE-020, BE-040, BE-041).
CREATE INDEX outbox_dead_idx ON outbox_events (id) WHERE dead;
