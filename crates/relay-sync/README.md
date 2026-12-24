# relay-sync

Deterministic, sans-I/O client synchronization (CE-028..CE-039). No runtime,
transport, storage, clocks, generated IDs, randomness, or logging. The existing
root `crates/*` workspace member includes this crate automatically.

Folder map:

- `src/lib.rs`: `SyncMachine`, durable cursor, buffered events and pending queue.
- `src/types.rs`: input/action ports; shared payloads come from `relay-protocol`.
- `src/tests.rs`, `src/send_tests.rs`: transition and reconciliation unit tests.
- `src/properties.rs`: fake atomic store and randomized convergence/crash tests.
- `proptest-regressions/`: saved random test cases, replayed before new cases.

The caller owns I/O and executes `handle(Input) -> Vec<Action>` effects in order:

1. Construct with the durable cursor. Feed **persisted** pending rows via
   `LocalSend` in ascending creation order, preserving their original IDs and
   bodies. Duplicate IDs keep the original pending payload. On process restart,
   reload only pending rows, excluding confirmed/failed rows.
2. `Connected` emits `SendHello`. Encode it using the shared `SyncHello` payload
   and envelope `PROTOCOL_VERSION`. Connection authentication belongs to the
   caller. `ServerFrame` is a correlated application input, not a new wire format.
3. Apply `ApplyBatch` events idempotently **in the same transaction as its
   cursor**. At most one transaction is outstanding. Report exactly one
   `BatchApplied { up_to }` after commit or `BatchFailed` after rollback, even
   if transport disconnects during application. A replacement connection waits
   for that result before sending its hello. If the process crashes after commit
   but before the callback/ack, recreate the machine from the persisted cursor.
4. Catch-up flushes at the shared 500-event page limit and `sync.caught_up`;
   live events flush immediately. A second page can buffer during application;
   exceeding that bound reconnects from the durable cursor. Non-contiguous events
   (including duplicates) discard the uncommitted buffer and request reconnect.
   Persisting the in-flight batch may finish first; no ack precedes its commit.
5. Only after catch-up has been persisted are pending messages sent, in original
   creation order. `MarkConfirmed` carries server `sequence_number`, never a
   client timestamp. The storage adapter orders confirmed messages using that
   number and deduplicates upserts by both message identities.
6. Resolve acceptance/error request IDs back to `client_message_id` before
   supplying them. For an own-user `message.new` event, resolve the pointed-to
   message and supply its `own_client_message_id`; supply `None` for other users.
   Shared `Event` contains no client message ID. An own echo confirms only after
   its batch commits; acceptance can confirm first. Conversation IDs must match.
7. Retryable errors keep messages queued and emit `Reconnect`. The caller must
   close the old transport, honor `retry_after_ms` for rate limiting, and feed
   `Connected` only for the replacement. There are no same-connection internal
   retries. Only the three CE-037 terminal message errors emit `MarkFailed`.
   Permanent read errors emit `MarkReadFailed` for the rejected position, which
   the caller must remove from durable intent without removing a newer read.
   Auth/version errors suspend sends until caller intervention. Uncorrelated
   errors never fail arbitrary pending rows. After the user explicitly requeues a
   failed row in storage, feed `UserRetry { client_message_id }` before its next
   `LocalSend`. This clears only the failed-ID guard; confirmed IDs remain final,
   and the resend keeps the original ID (CE-034/037, ADR-032).
8. Unknown frames do nothing. Unknown event types still participate in atomic
   cursor advancement; their effects are ignored by the caller's event reducer.

`ResetSnapshot` suspends sync while preserving pending sends and waits for any
in-flight transaction to finish or roll back before requesting replacement.
During reset, event and caught-up frames are dropped. The caller captures the
event head before fetching the snapshot, atomically replaces synced state while
preserving `pending_sends`, and stores that head as the durable cursor. It then
feeds `SnapshotApplied { head }`, which sets the machine cursor and emits
`SendHello { cursor: head }` (or waits for `Connected` if disconnected).
It also forgets every receipt position, since a snapshot can hold lower ones than the
machine saw before; the caller registers the committed positions again with
`ConversationKnown` and unconfirmed reads with `LocalRead`.
Premature completion while a batch is outstanding and completion outside a reset
are ignored. Pending sends resume in creation order only after the next
`sync.caught_up` and any catch-up batch commits. Head acquisition and snapshot
I/O belong to the relay-core caller (CE3); `SyncResetRequired` has no head field
(`crates/relay-protocol/src/lib.rs:104`).

The caller owns the ADR-056 snapshot budget across machines and reconnects:
count each attempt before its first request, including failures, and clear the
count only after a contiguous event batch advances the durable cursor. On a
third reset request, drop the machine without feeding `SnapshotApplied`; an
explicit Retry or lifecycle resume starts a fresh budget.

Inputs/actions and machine state intentionally have no `Debug` implementation:
they can retain message bodies. Completed identities are retained for this
machine's lifetime; the caller creates a fresh machine per signed-in account.
Durable idempotency belongs to storage rather than these in-memory identities.

Behavioral sources:

- Sans-I/O scope: `prj-docs/04_repository_structure.md:184`;
  `docs/governance/06_client_engine.md:231`.
- Atomicity, handshake, gaps and reset:
  `docs/governance/06_client_engine.md:239`–`:277`;
  `docs/governance/05_protocol.md:314`–`:352`.
- Resend order, dedupe, ordering, errors and compatibility:
  `docs/governance/06_client_engine.md:279`–`:325`;
  `docs/governance/05_protocol.md:65`, `:169`, `:354`.
- Shared pointer/acceptance payloads and limits:
  `crates/relay-protocol/src/lib.rs:50`, `:58`, `:66`, `:92`, `:174`, `:209`.

Evidence: transition tests cover each input/action, including apply failures and
the catch-up/live race. `proptest_arbitrary_transport_and_apply_crashes_converge` checks
random drops, duplication, reordering, reconnects and crashes before/after local
commit, then reliable replay: exact server event state, no duplicate application,
cursor equal to head, and each pending send confirmed once.
`sync_snapshot_reset_completion_drops_frames_and_handles_disconnect` covers reset
frame isolation and reconnect; `sync_snapshot_reset_rejects_completion_until_batch_finishes`
covers the transaction barrier. The property test
`proptest_sync_snapshot_reset_resends_pending_in_creation_order_after_caught_up` covers
arbitrary snapshot heads and pending creation order across reset completion.

The change exceeds WF-009's suggested 400 lines because this is one complete
state machine with its required transition and property tests. `src/lib.rs` and
`src/receipt_tests.rs` exceed SOL-006's 400-line limit. No adapter or dependency is added.
