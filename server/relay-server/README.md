# Relay server

`GET /healthz` reports process liveness without checking dependencies (`OPS-015`).
`GET /readyz` checks PostgreSQL only (`OPS-016`), returning `200` when the
server is not draining (`OPS-018`) and `SELECT 1` completes within the 2-second
whole-probe deadline (`ADR-044`), and `503` while draining or on database
failure or timeout.
`GET /metrics` is served only on the separate internal listener configured by
`RELAY_METRICS_ADDR` (`OPS-017`, `ADR-028`), never on `RELAY_BIND_ADDR`. Leaving
`RELAY_METRICS_ADDR` unset is for local development and tests only; every
deployment MUST set `RELAY_METRICS_ADDR` to loopback or the internal monitoring
network and MUST NEVER publish the metrics port publicly.

`RELAY_CONTACT_STOPS` defaults to off. Turn it on only when every running
server instance enforces contact stops, as required by ADR-063.
`RELAY_MATCHING` defaults to off; enabling it requires `RELAY_CONTACT_STOPS=true`.

| Folder | Responsibility |
|---|---|
| `src/modules/` | Application use cases and repository ports by table owner. |
| `src/observability/` | Prometheus `ServerMetrics`, `OutboxMetrics` and `WsCloseMetrics` adapters, and internal `/metrics` listener (`ADR-028`). |
| `src/infrastructure/postgres/` | PostgreSQL repositories, including the outbox writer and store. |
| `src/infrastructure/outbox/` | Notification pointers, outbox ports, retry constants, and bounded in-process WakeBus. |
| `src/infrastructure/email/` | SMTP email adapter. |
| `src/transport/` | HTTP and WebSocket transport. |
| `migrations/` | Forward-only schema migrations. |
| `tests/` | Server integration tests; `outbox_pg.rs` covers rollback, parallel claims, retry, dead-letter exclusion, and cleanup; `receipts_pg.rs` and `ws_receipts_pg.rs` cover delivery/read receipts and WebSocket wiring. |

The outbox writer uses the send transaction. Each publisher worker owns a separate
`PgOutboxStore`: claim at most 100 `wake` rows, settle each with `mark_published`,
`mark_failed`, or `mark_dead`, then the batch commits. Dropping an unfinished store
rolls back the entire batch so its rows can be claimed again (ADR-007, BE-017/018).
`mark_failed` takes the next attempt time; the publisher applies `backoff(attempts)`
and `MAX_ATTEMPTS`. Cleanup uses `now - PUBLISHED_RETENTION` as its cutoff. These
policy constants are tunable before G3 (design note §7/§12).

Push jobs have their own worker and `PgPushHandoverStore` (ADR-059): one job per
transaction, so a failing one holds up neither wakes nor other pushes. Sending is
switched off, so every job settles as `not_configured` and no alert leaves the server;
`published_at` means "handed over", never "sent". The switch in `push_delivery_control`
must stay off: this server cannot create attempts yet, and while it is on, push jobs
stay pending and `relay_outbox_batch_errors_total` rises.
Administrators can inspect the switch with `relay-server push-delivery status` and
switch it off with `push-delivery off`. `push-delivery on` returns an error until
this server can send alerts. The first activation time is retained across changes.

Authenticated devices can register or clear an FCM token through
`PUT /v1/devices/current/push-address` (ADR-041). Registrations are limited to
ten per device per hour in each server process; clearing is exempt. A background
job clears registrations older than 270 days. This server reports notifications
as unavailable at sign-in because it cannot send alerts yet.

Wake subscriptions hold one optional event head per receiver; `None` means no hint
yet. Hints may be lost or reordered; consumers catch up from PostgreSQL by cursor
(ADR-009, ARC-035). The outbox publisher exports `relay_outbox_attempts_total`,
`relay_outbox_batch_errors_total`, `relay_outbox_dead_letter_total`,
`relay_outbox_dead_letter_rows`, `relay_outbox_lag_seconds`,
`relay_outbox_purged_total`,
`relay_push_handovers_without_attempt_total` (`reason="not_configured|before_start|not_a_message|event_missing|no_device"`), `relay_push_oldest_due_waiting_age_seconds` (zero while switched off), `relay_push_attempts_purged_total`, and `relay_retention_runs_total` (`job="outbox_cleanup|push_cleanup|push_address_cleanup"`), and `relay_receipt_requests_total` (`operation="ack|read"`, `outcome="advanced|unchanged|rejected|reset_required|inactive|error"`), with alerting rules in
`infrastructure/monitoring/prometheus/alerts.yml` (`OPS-010`, `BE-020`, `ADR-028`).

The WebSocket safety poll compares each positioned connection with the durable
event log every 15 seconds, with a device-derived first phase (`ADR-057`,
`BE-027`). Position starts when `sync.caught_up` is queued, advances with
queued events, and is cleared by a new hello or reset. A tick without position
does no query; recovery waits for a successful hello. A read already in flight
can delay the comparison, and missed ticks collapse. Under prompt scheduling a
comparison starts within 15 seconds when idle, or after the active read and at
most one waiting frame; this does not bound event delivery. Poll activity does
not extend the inbound idle deadline. Storage errors retain the last queued
position and retry on a later tick.

`relay_ws_safety_polls_total{outcome}` records completed comparisons as
`current`, `behind`, `reset`, `no_position` or `error`; cancelled polls do not
count. `behind` also includes polls that beat a normal wake, so it is not a
lost-wake counter. Labels contain no identifiers. No poll alert or threshold is
defined. The dropped-hint PostgreSQL test runs in CI; Redis outage and the
separate outbox-crash evidence remain open.

`RELAY_DELETION_ON_OWNER_ONLY_SERVER` defaults to false. It is only for a private
server whose owner is its sole user. Follow the [account deletion runbook](../../docs/runbooks/account-deletion.md) before enabling it.
