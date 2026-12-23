# ADR-029: Pre-snapshot Event Head

- **Status:** Accepted (by the project owner, 2026-12-09); Superseded by [ADR-056](ADR-056-reset-on-unrepresentable-user-events.md) (only the clause that a further reset during a snapshot always starts a fresh attempt; the rest stays in force)
- **Date:** 2026-12-09
- **Deciders:** project owner

## Context

The reset algorithm requires a per-user event head captured **before** fetching the snapshot, but leaves its transport unspecified (`prj-docs/02_architecture_and_decisions.md:89`, §3.2 step 6). `PRO-038` repeats this requirement (`docs/governance/05_protocol.md:346`); `CE-033` also requires atomic replacement of synced state, preservation of `pending_sends`, and storage of that captured head as the cursor (`docs/governance/06_client_engine.md:271`). `ADR-015` establishes per-user event counters and 30-day event retention (`docs/adr/ADR-015-per-user-event-log-and-cursor-sync.md:13`).

The missing link is visible in the current implementation:

- `SyncResetRequired {}` has no fields (`crates/relay-protocol/src/lib.rs:102`), and its version 1 golden frame has an empty payload (`docs/protocol/fixtures/ws/sync_reset_required.json:1`; fixture conventions: `docs/protocol/README.md:3`).
- `SyncService::page` reads the user's head, then returns a head-less `ResetRequired` when the cursor is ahead of it or too far behind (`server/relay-server/src/modules/sync/service.rs:46`). The WebSocket handler consequently sends the empty payload (`server/relay-server/src/transport/ws/handler.rs:262`). The PostgreSQL adapter reads committed `user_event_counters.last_event_seq`, returning zero for a user without a counter (`server/relay-server/src/infrastructure/postgres/sync.rs:128`). This proposal does not change reset eligibility or retention policy.
- The snapshot HTTP surface lists conversations and pages messages; its response types contain conversation sequence numbers, not a per-user event head (`docs/adr/ADR-027-chat-http-surface.md:71`, `docs/adr/ADR-027-chat-http-surface.md:97`; `crates/relay-protocol/src/http.rs:263`, `crates/relay-protocol/src/http.rs:318`). These two cursor scopes are distinct (`prj-docs/02_architecture_and_decisions.md:77`).
- The sans-I/O machine already accepts `SnapshotApplied { head }` and hellos from that cursor; head acquisition belongs to its relay-core caller, CE3 (`crates/relay-sync/src/lib.rs:106`, `crates/relay-sync/README.md:53`). Captain context §24 identifies this acquisition gap as unresolved (`/Users/tr/Documents/relay-captain/g2/CONTEXT.md`, §24).

This ADR proposes only how to acquire the head. It does not authorize implementation while Proposed (`DEC-001`, `DEC-003`, `DEC-004`).

## Decision

Recommend **option A: include the captured head in `sync.reset_required`**, binding only if the project owner accepts this ADR.

### Head capture and reset sequence

1. The server retains the committed head **H** read for the authenticated user's reset decision and carries that exact value through the sync result to the WebSocket response. It does not read a later head while encoding the frame. H belongs to the caller, never to a user ID supplied by a client. This uses the existing head read described above; it does not make the subsequent HTTP snapshot one database transaction with that read.
2. Extend the shared payload with `head: Option<EventSeq>`, using `#[serde(default, skip_serializing_if = "Option::is_none")]`. An upgraded server always sends `Some(H)` on both reset paths. Absence or JSON `null` decodes to `None`, never to `EventSeq(0)`; an explicitly supplied zero remains a valid head for an empty log (current adapter behavior: `server/relay-server/src/infrastructure/postgres/sync.rs:141`). Keep the existing frame type and envelope version **1**.
3. The client retains H before starting any snapshot request and fetches the existing conversation list and latest messages. It atomically replaces synced local state and stores **exactly H**, preserving `pending_sends`, then supplies `SnapshotApplied { head: H }` and resumes `sync.hello` from H (`CE-033`; existing completion contract: `crates/relay-sync/README.md:53`). In the ahead-of-head recovery case, H can be lower than the old cursor; taking `max(old_cursor, H)` would defeat the reset.
4. Events committed after H are replayed through normal catch-up, including events committed between the decision and snapshot start, during pagination, or after snapshot completion. Snapshot/replay overlap must remain idempotent, contiguous batches and cursor changes must commit together, and pending sends wait for the subsequent `sync.caught_up` (`prj-docs/02_architecture_and_decisions.md:86`, `prj-docs/02_architecture_and_decisions.md:90`, `prj-docs/02_architecture_and_decisions.md:92`; `PRO-035`–`PRO-039`). If H expires during a long snapshot, a further reset starts a fresh attempt with a fresh head rather than skipping forward.

Capturing H with the reset decision avoids an extra round trip and ensures the client has its boundary before any snapshot fetch. It is not a guarantee of a globally consistent multi-request snapshot: correctness still depends on fetching the required snapshot pages and replaying every retained event after H.

### Compatibility and rollout

`PRO-013` keeps additive optional fields on the existing version; `PRO-014` requires unknown fields to be ignored. `PRO-015` requires a version bump plus N/N-1 support with a documented deprecation window for breaking changes (`docs/governance/05_protocol.md:107`, `docs/governance/05_protocol.md:115`, `docs/governance/05_protocol.md:123`).

| Pair of releases | Wire compatibility | Reset behavior |
|---|---|---|
| Previous client, upgraded server | Yes: the previous empty struct ignores the new field under `PRO-014`. | Previous behavior remains; the extension cannot supply missing logic in an old client. |
| Upgraded client, previous server | Yes: an empty payload defaults to `head: None`. | No safe head is available from that response. Keep local synced state, cursor, and pending sends intact; suspend snapshot completion and surface that recovery requires a server upgrade. |
| Upgraded client, upgraded server | Yes: the optional field carries H. | Perform the reset sequence above. |

Thus A is **N/N-1 compatible at the wire level**, with no protocol version bump; N/N-1 here describes adjacent software releases still using protocol version 1, not a newly introduced protocol version 2. Full snapshot recovery is **not** provided for an upgraded client against a head-less previous server. Deploy head-emitting servers first, then enable CE3 recovery. Never substitute zero, the old cursor, a snapshot maximum, or a head fetched after the snapshot for a missing head. Requiring this field for frame deserialization or redefining existing cursor semantics would be a breaking change subject to `PRO-015`, not part of this additive proposal.

### Follow-up work only if accepted

- **Protocol and documentation:** extend `SyncResetRequired` in `crates/relay-protocol/src/lib.rs`; retain the legacy empty golden frame and add a head-bearing frame under `docs/protocol/fixtures/ws/`; document capture timing, missing-head handling, and the rollout matrix in `docs/protocol/README.md`. Keep a single shared wire definition and the existing version (`PRO-001`, `PRO-013`–`PRO-015`).
- **Server:** carry H through the sync reset outcome/error and facade into `transport/ws/handler.rs`, populating it for both stale and ahead-of-head cursors; adapt their callers, fakes, and tests. Reuse the sync repository's authenticated per-user head read; no new endpoint or head query is needed.
- **Client CE3:** retain the optional head exposed by relay-network's decoded reset frame (`crates/relay-network/src/ws/client.rs:527`), associate H with the active snapshot attempt, and pass it through relay-core's storage replacement and `SnapshotApplied` completion. Update any necessary sync input/action adapters without teaching the sans-I/O machine HTTP or storage I/O. Reject stale completions from abandoned attempts; keep the missing-head path non-destructive.
- **Named acceptance tests (to add, not executed by this docs task):**

  | Test name | Required evidence |
  |---|---|
  | `sync_reset_required_head_golden_roundtrip` | Head-bearing golden frame round-trips; legacy empty payload and `null` decode to `None`; explicit zero is `Some(EventSeq(0))`; unknown fields are tolerated. |
  | `sync_reset_required_n_minus_one_compatibility` | Previous decoder accepts the extended payload; upgraded decoder accepts the old fixture with unchanged envelope version. |
  | `sync_reset_required_carries_decision_head` | Server emits the same authenticated user's committed H used for each reset condition even if a new event commits before encoding. |
  | `sync_reset_required_network_preserves_head` | relay-network forwards present and absent heads to the CE3 adapter without inventing a value. |
  | `sync_snapshot_reset_replays_concurrent_events` | Events committed after H before/during/after paginated snapshot reads are replayed without gaps or duplicate effects; an event omitted from an earlier snapshot page is recovered. |
  | `sync_snapshot_reset_atomic_preserves_pending_sends` | Snapshot state and cursor H commit together, including when H is below the old cursor; failure/crash preserves pending sends and cannot persist a cursor without its state. Hello uses H; sends resume only after catch-up commits. |
  | `sync_snapshot_reset_missing_head_preserves_state` | A head-less server causes no snapshot replacement or cursor advance and no pending-send loss. |
  | `sync_snapshot_reset_ignores_abandoned_completion` | A superseded snapshot attempt cannot install its old head; a further reset acquires a fresh H. |

## Consequences

- **Positive:** Captures the required boundary with the existing reset decision; no extra network request, endpoint, dependency, or snapshot response field is needed. Concurrent changes after H remain recoverable through the existing event stream.
- **Negative:** Requires coordinated protocol, server, and CE3 follow-up plus a server-first rollout. Optional decoding alone does not make head-less servers capable of safe recovery. Snapshot reads remain separate operations, and replay overlap, crash atomicity, and retention expiry still need the tests above.

## Alternatives considered

| Option | Pros | Cons | `PRO-015` compatibility impact |
|---|---|---|---|
| **A — optional `head: EventSeq` in `sync.reset_required` (recommended)** | Head captured with the reset decision; no extra round trip; uses the existing per-user counter. | Requires propagation through reset results and client adapters; a missing field needs explicit handling. | Additive `Option<EventSeq>` with serde default is wire-compatible in both directions under `PRO-013`/`PRO-014`; retain version 1. End-to-end limitation and rollout are stated above. A mandatory field would instead require a version bump and N/N-1 support. |
| **B — new HTTP head endpoint, e.g. `GET /v1/sync/head`** | A fresh authenticated head request before the first snapshot read provides a safe boundary independently of the reset frame; leaves that frame unchanged. | Extra round trip, route, shared response type, auth/error wiring, and tests; no atomic association with the original reset decision. A previous server lacks the route. This is an alternative, not an approved endpoint. | Leaves the WS version unchanged and old clients unaffected; a new client cannot rely on the endpoint against a previous server. That pairing needs rollout gating or a separately documented safe fallback. Any breaking WS changes would still invoke `PRO-015`. |
| **C — maximum `event_seq` observed in snapshot responses** | Appears to avoid a separate head request if snapshot responses supplied those values. | Current responses supply no such field, and message sequence numbers are not per-user event sequences (context citations above). Even adding event sequences cannot establish a boundary before all reads. Empty snapshots supply no maximum; bounded message pages omit other event kinds. | Adding optional response metadata could be wire-additive, but changing cursor semantics to this maximum violates `PRO-038`/`CE-033`. A version bump and N/N-1 support would not repair its data-loss flaw; reject it. |

For C, consider an illustrative interleaving: the client reads conversation A, then event **H+1** changes A after that read. It later reads conversation B after event **H+2** changes B. Choosing the maximum H+2 and resuming with `event_seq > H+2` skips H+1, whose effect was absent from A's snapshot. No later event need reveal the gap. A head captured **before either read** ensures both changes replay; deriving a head after the reads has the same flaw (`PRO-038` rationale: `docs/governance/05_protocol.md:346`; cursor scopes: `prj-docs/02_architecture_and_decisions.md:77`).

## Revisit when

- Before enabling CE3 snapshot recovery, confirm head-emitting servers are deployed and the compatibility and race tests above pass.
- If recovery must work against head-less previous servers, revisit the acquisition mechanism or supply a separately specified safe compatibility path before enabling that pairing.
- If retention expiry repeatedly interrupts snapshots, snapshot reads move to lagging replicas, or snapshot pagination cannot enumerate the required state during concurrent writes, re-evaluate the boundary and snapshot consistency guarantees.
- If `head` must become required or event cursor semantics change, apply `PRO-015` with a version bump, N/N-1 support, and a documented deprecation window before implementation.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`–`DEC-004`, `DEC-010`–`DEC-013`).
- `docs/governance/05_protocol.md` (`PRO-001`, `PRO-013`–`PRO-015`, `PRO-034`–`PRO-039`).
- `docs/governance/06_client_engine.md` (`CE-028`–`CE-033`, `CE-038`–`CE-039`).
- `docs/governance/13_workflow.md` (`WF-005`–`WF-006`, `WF-014`, `WF-031`–`WF-034`).
