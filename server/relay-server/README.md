# Relay server

`GET /healthz` reports process liveness without checking dependencies (`OPS-015`).
`GET /readyz` checks PostgreSQL only (`OPS-016`), returning `200` when the
server is not draining (`OPS-018`) and `SELECT 1` completes within the 2-second
whole-probe deadline (`ADR-044`), and `503` while draining or on database
failure or timeout.

| Folder | Responsibility |
|---|---|
| `src/modules/` | Application use cases and repository ports by table owner. |
| `src/infrastructure/postgres/` | PostgreSQL repositories, including the outbox writer and store. |
| `src/infrastructure/outbox/` | Notification pointers, outbox ports, retry constants, and bounded in-process WakeBus. |
| `src/infrastructure/email/` | SMTP email adapter. |
| `src/transport/` | HTTP and WebSocket transport. |
| `migrations/` | Forward-only schema migrations. |
| `tests/` | Server integration tests; `outbox_pg.rs` covers rollback, parallel claims, retry, dead-letter exclusion, and cleanup. |

The outbox writer uses the send transaction. Each publisher worker owns a separate
`PgOutboxStore`: claim at most 100 rows, settle each with `mark_published`,
`mark_failed`, or `mark_dead`, then the batch commits. Dropping an unfinished store
rolls back the entire batch so its rows can be claimed again (ADR-007, BE-017/018).
`mark_failed` takes the next attempt time; the publisher applies `backoff(attempts)`
and `MAX_ATTEMPTS`. Cleanup uses `now - PUBLISHED_RETENTION` as its cutoff. These
policy constants are tunable before G3 (design note §7/§12).

Wake subscriptions hold one optional event head per receiver; `None` means no hint
yet. Hints may be lost or reordered; consumers catch up from PostgreSQL by cursor
(ADR-009, ARC-035). Increment 1b writes wake rows only. Publisher/bootstrap wiring
and dead-letter alerting belong to CH6; Redis arrives with a second server instance.
