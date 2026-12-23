# ADR-057: Scope of the 15-Second WebSocket Safety Poll

- **Status:** Accepted
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23

## Context

`BE-027` requires a head comparison every 15 seconds for every connected device. That wording leaves unpositioned connections, ticks during active reads, and storage errors undefined. This ADR changes `BE-027` to define those cases. Its protected outcome stays: events are recovered from the durable log without depending on wake-ups (`ADR-009`).

The current server (`server/relay-server/src/transport/ws`) does not run this poll yet. In `origin/main` and commit `18001fa`, `last_sent` updates as events queue. A rejected or failing later `sync.hello` can leave `last_sent` and `wake_rx` active unless `sync.reset_required` or an unsupported version occurs. `PgPool` sets a 5-second `ACQUIRE_TIMEOUT` in `infrastructure/postgres/mod.rs`. `PgSyncRepository` and `SyncService::page` have no query timeout.

## Decision

Change `BE-027` for every connected WebSocket device while keeping durable-log recovery independent of wake-ups:

1. **Poll position:** Poll position is its own state, separate from `last_sent` and unpersisted `sync.ack`. It exists only from the moment `sync.caught_up` is queued on this connection. It starts at the last event queued by that hello, or the reported `head` when that hello queued nothing, and advances as wake or poll pages queue events. Under `SyncService::page`, those two values cannot differ when events are queued: `caught_up` requires `last.event_seq == head` after raising `head` to `last.event_seq` if newer commits appeared between `head` and `page_events`, and `after == head` on an empty trailing page. No event can be skipped because `user_event_counters` serializes per-user sequence allocation, so every committed event up to that value was already queued or at or before `hello.cursor`. Starting to handle a new `sync.hello` removes poll position. Only queuing that hello's `sync.caught_up` restores it. If that hello fails, no poll position exists until a later hello succeeds. `sync.reset_required` removes poll position. Existing `sync.hello` and `wake_rx` behavior after a failed later hello stays unchanged. The poll simply treats that state as having no position.
2. **Timer:** Start one 15-second timer per connection. As a new choice of this ADR, spread each connection's first tick deterministically within 15 seconds by `device_id`. `sync.hello`, `sync.reset_required`, and inbound frames never restart this timer. Poll reads and poll events never refresh the 60-second idle timer (`PRO-028`).
3. **Comparison with a position:** Compare poll position with PostgreSQL `head`. If equal, queue nothing. If behind within `RESET_THRESHOLD`, page up to `SYNC_PAGE_SIZE`, alternating with at most one inbound frame between pages (`18001fa`). Starting to handle a new `sync.hello`, a `sync.reset_required` or a connection close cancels the remaining pages of the current poll. Update poll position per queued event and omit `sync.caught_up`. If ahead of head, lag exceeds `RESET_THRESHOLD`, or a row is unrepresentable, follow the existing `BE-014` and `ADR-056` path.
4. **Tick without a position:** Make zero database queries, send no frame, and record `no_position`. Recovery waits for `sync.hello`. Silent connections close at 60 seconds (`PRO-028`). Kept-alive connections close with `4001` at 15-minute token expiry plus 30-second grace unless refreshed (`PRO-032`). Limits cap users at 5 devices and 20/minute per-IP upgrades (`SEC-021`).
5. **Tick during a running read:** A running `sync.hello` or page read never satisfies a due tick. Collapse missed ticks into one owed poll. Run it directly after the running read and at most one waiting inbound frame. Evaluate the poll under the state that frame left behind. No position records `no_position`. Closing runs no poll. Resume the 15-second cadence without bursts.
6. **Storage errors:** On a `Storage` error, send no `error` frame and keep the wake subscription. Pages already queued stay queued. Poll position is the last queued event. The next tick continues from there. Clear the owed poll so the loop does not spin.

As a new choice of this ADR, record aggregate outcomes (`current`, `behind`, `reset`, `no_position`, `error`) without IDs or bodies (`SEC-001`, `ADR-028`). Define no alert thresholds or configurable intervals.

**Comparison start bound:** With a poll position, a fresh comparison starts within 15 seconds under prompt scheduling when idle, or after the running read and at most one waiting frame. It sees commits made before its head query takes its snapshot. Later commits wait for their wake or the next tick. Finding events then waits on `ACQUIRE_TIMEOUT` (`infrastructure/postgres/mod.rs`) and un-timed queries (`PgSyncRepository`, `SyncService::page`). Queuing waits on page turns and closes with `4008` on 256-frame overflow (`BE-033`). Socket delivery happens in `write_frames`. Resets trigger `sync.reset_required` recovery (`PRO-038`). No start bound holds without a position, under a blocked handler or query, or during `ADR-052` closure.

**Required tests (`TST-004`, `TST-009`, `REL-020`):**
- Paused-time unit tests (`tokio::time::pause`, no sleeps) for: poll position lifecycle across an initial multi-page `sync.hello` that fails on a later page, failed later `sync.hello`, and `sync.reset_required`; timer spread and idle-timer isolation; equal, behind, ahead-of-head, and `ADR-056` cases; `no_position`; owed-poll collapse, one waiting frame, state-changing frames, and continuously ready inbound frames where at most one runs before the owed poll and between two pages; a new `sync.hello` between two poll pages (once failing and once succeeding) with no event sent twice, out of order, or from a stale position; a connection close between two pages; storage error on first read and after a queued page.
- A real-PostgreSQL dropped-wake test across multiple devices: use per-connection test-only signals for poll start and end. Commit the event before the jump. Hold each poll before its database read. Resume time before real I/O, with no automatic advance of paused time while real I/O is awaited, and assert delivery on each connection. `REL-020` also requires the separate outbox crash test, which this ADR does not cover.

**Pending rule edit (applied with acceptance on 2026-12-23):** Update `BE-027` in `docs/governance/04_backend.md`:
- **Rule:** `Each gateway MUST run a safety poll every 15 seconds per connected device, skipping any comparison while no poll position exists, delaying and collapsing missed ticks during an active hello or page read, and otherwise running a head comparison and catch-up from the durable log when behind.`
- **Enforced by:** ``review:Does a dropped-hint or Redis-outage check prove that every connected device with a poll position catches up through the 15-second safety poll, and that a device without one recovers through its next `sync.hello`?``
- **Source:** append `ADR-057` (`doc 02 §2 (prj-docs/02_architecture_and_decisions.md:62); ADR-009 (prj-docs/02_architecture_and_decisions.md:177); ADR-057`).

## Consequences

- **Positive:** Resolves `BE-027` scope without breaking `PRO-034`, `PRO-035`, or `PRO-038`. Avoids missed post-read commits and reconnect storms. Makes `REL-020` wake tests deterministic.
- **Negative:** Idle connections without `sync.hello` run `no_position` ticks until idle or auth close. Active reads delay comparison start. Storage errors wait 15 seconds.

## Alternatives considered

- **Keep literal BE-027 wording:** Rejected because unpositioned connections and active reads conflict with `PRO-034` and `PRO-038`.
- **Default missing position to 0:** Rejected because streaming from `0` violates `PRO-034`, `PRO-035`, and `PRO-038`.
- **Use `sync.ack`:** Rejected because `sync.ack` is unpersisted and lags queued events, breaking `PRO-035` order.

## Revisit when

A pre-hello timeout is needed or `REL-026` load measurements require changing the interval or batching.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-009`, `DEC-011`, `DEC-013`)
- `docs/governance/04_backend.md` (`BE-014`, `BE-026`, `BE-027`, `BE-033`)
- `docs/governance/05_protocol.md` (`PRO-024`, `PRO-028`, `PRO-032`, `PRO-034`, `PRO-035`, `PRO-038`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-021`)
- `docs/governance/10_testing_quality.md` (`TST-004`, `TST-009`)
- `docs/governance/12_release_gates.md` (`REL-020`, `REL-023`)
- `ADR-009`, `ADR-028`, `ADR-052`, `ADR-056`
