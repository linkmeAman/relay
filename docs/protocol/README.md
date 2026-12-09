# Protocol fixtures

The JSON fixtures are golden examples of version 1 wire frames from
`prj-docs/03_technology_stack.md` §3. Protocol tests deserialize and
serialize them to detect compatibility changes.

Changing or removing an existing fixture is a compatibility event: the PR
must carry the `compat` label and document its impact on deployed clients
(PRO-005).

## `sync.reset_required` pre-snapshot head (`ADR-029`, `PRO-013`–`PRO-015`, `PRO-038`)

- **Capture timing:** The server captures the authenticated caller's committed
  per-user event head `H` (`user_event_counters.last_event_seq`, or `0` when
  no counter row exists) at the moment of the reset decision and carries that
  exact `H` into `sync.reset_required` (`payload.head = Some(H)`) without
  re-reading the counter while encoding the frame. Because `H` is captured
  before any snapshot HTTP request begins, events committed concurrently
  before, during, or after snapshot reads are replayed when the client resumes
  `sync.hello` from `H`.
- **Missing-head handling:** `payload.head` is `Option<EventSeq>` (additive on
  protocol version `1`). An absent `head` field or JSON `null` decodes to
  `None` (never `0`), whereas an explicit `0` decodes to `Some(EventSeq(0))`
  for an empty event log. When `head` is `None`, an upgraded client must not
  substitute `0`, its previous cursor, a snapshot maximum, or a post-snapshot
  head; it must keep local synced state, cursor, and `pending_sends` intact,
  suspend snapshot completion, and surface that recovery requires a server
  upgrade.
- **Rollout matrix (version `1` N/N-1 wire compatibility):**

| Pair of releases | Wire compatibility | Reset behavior |
|---|---|---|
| Previous client, upgraded server | Yes (`PRO-014` ignores unknown `head` field) | Previous client behavior remains; extension cannot add missing client logic. |
| Upgraded client, previous server | Yes (empty payload defaults to `head: None`) | No safe head available; keep local synced state, cursor, and `pending_sends` intact and suspend snapshot completion until server upgrade. |
| Upgraded client, upgraded server | Yes (`head: Some(H)`) | Client retains `H`, fetches snapshot, atomically replaces synced state while preserving `pending_sends`, stores `H`, and resumes `sync.hello` from `H`. |

Deploy head-emitting servers before enabling client snapshot recovery.
