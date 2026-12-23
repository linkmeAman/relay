-- Lookup indexes for delivery acknowledgement queries (ADR-053; BE-023, BE-040, BE-041, BE-042).
-- Plain CREATE INDEX (not CONCURRENTLY): Relay runs one server with a maintenance window,
-- matching 0004_email_codes_retention.sql and 0005_outbox_dead_index.sql.

CREATE INDEX devices_user_id_id_idx
    ON devices (user_id, id);

CREATE INDEX conversation_members_user_conv_idx
    ON conversation_members (user_id, conversation_id);
