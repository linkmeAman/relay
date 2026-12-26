# Receipt Writers Rollout and Rollback (`ADR-053`)

Before deploying any `relay-server` build that wires `sync.ack` and `conversation.read` receipt writers, complete every step below. Without both the recorded readers artifact and the client inventory, do not deploy.

Sources: Accepted [ADR-053](../adr/ADR-053-receipt-event-actor-and-cursor-representation.md), [ADR-040](../adr/ADR-040-replaced-connection-close-code.md); `BE-023`–`BE-025`, `BE-042`, `PRO-012`, `PRO-014`, `PRO-040`, `SEC-011`, `SEC-037`, `WF-014`.

## 1. Readers first (`ADR-053`)

Before any writer serves a shared or tester database, deploy and verify a named, retained, **readers-only** artifact (a `relay-server` build that can read `message.delivered` and `message.read` events from `user_events`, and does **not** write them) on every server process that reads `user_events`. Its commit MUST be in the range **at or after `9fa72f3` and before this writer change** (so `sync.ack` and `conversation.read` writers are not wired). Record its details below before deploying a writer:

| Item | Recorded value |
|---|---|
| Readers-only commit (`>= 9fa72f3` and `<` writer change) | |
| Retained artifact SHA-256 / tag | |
| Required migrations applied | At least `0007` and `0008` |
| Deployment & readers-only verification evidence | |

Verify the retained readers-only artifact before the rollout:

1. **Commit range & artifact integrity:** Confirm the recorded commit is an ancestor of the writer commit, at or after `9fa72f3`, and before this writer change (`git merge-base --is-ancestor 9fa72f3 <commit>`), and verify every running server process that reads `user_events` matches the retained artifact SHA-256 / tag.
2. **Reads receipts, writes none:** Verify on a disposable DB (or pre-rollout check) with migrations `0007` and `0008` applied that `sync.hello` reads `message.delivered` and `message.read` rows from `user_events` without error, while sending `sync.ack` or `conversation.read` does not advance `devices.acked_event_seq` or `conversation_members.last_read_sequence`, inserts no receipt events, and exports no `relay_receipt_requests_total` series on `/metrics`.

## 2. Rollback floor

Once any `message.delivered` or `message.read` row exists in `user_events`, never roll back below the recorded retained **readers-only** artifact (commit at or after `9fa72f3` and before this writer change). Stopping writers does not remove already-written events, and a `v0.1.1` server rejects those event types and fails affected sync reads (`ADR-053`).

## 3. Early testing

Early testing of receipt writers uses isolated, disposable databases only—never a shared or tester database whose servers or clients have not met steps 1 and 4.

## 4. Client condition

Before enabling writers on a shared or tester database, inventory every client build in use (including any build between `#70` and PR6a built to support `4012`). Such builds advance past `message.delivered` / `message.read` events without storing them, so receipt state is not persisted locally.

- Upgrade each such build to PR6a, retire it, or keep it away from writing servers.
- **No client release from `main` between `#70` and PR6a while any server writes receipts.**

| Anonymous inventory row | Client type (phone/CLI) | Version/build or artifact hash | Action (upgraded to PR6a / retired / isolated) | Checked at deployment |
|---|---|---|---|---|
| 1 | | | | |

## 5. Enforcement

There is no runtime feature switch (`R2`). The operator completes both the readers artifact record (step 1) and the client inventory (step 4) before deploying PR 3b-2; without both, do not deploy.

## 6. Stop and recover

If an issue is found after receipt events exist:

1. Deploy the recorded retained **readers-only** server artifact (step 1) to stop writing new receipts while keeping `user_events` readable.
2. Keep the database intact; never downgrade migrations or truncate `user_events`.
3. Fix forward and redeploy once verified.

## 7. Expected effects

- The first `sync.ack` after rollout can report previously unacknowledged messages as `message.delivered` (at most one `message.delivered` event per conversation).
- Idle older clients (`v0.1.1`) do not send `sync.ack` after an empty `sync.caught_up`, so delivery confirmation for their already-caught-up messages waits until their next received event or client upgrade (`ADR-053`).
- Single server process only until Redis revocation/wake fan-out exists (`BE-028`, `SEC-011`).

Monitor `relay_auth_response_boundary_overruns_total` for account response boundary overruns (ADR-071).
