-- Partial index for the push claim (ADR-059; BE-017, BE-040, BE-041, BE-042). It runs at every
-- poll with LIMIT 1, for which the planner otherwise walks the primary key through all published
-- rows of the last seven days. N-1 servers claim both topics together and keep using
-- outbox_pending.
-- Plain CREATE INDEX for the reason given in 0008: outbox writers, message sends included, wait
-- while it is built. The timeout limits only the wait for older writers, behind which new ones
-- would queue; when it expires, nothing has changed and the migration can be repeated.
SET LOCAL lock_timeout = '5s';

CREATE INDEX outbox_push_pending_idx ON outbox_events (id)
    WHERE topic = 'push' AND published_at IS NULL AND NOT dead;
