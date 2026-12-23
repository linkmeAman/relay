# ADR-056: Reset on Unrepresentable User Events

- **Status:** Accepted
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)
- **Supersedes:** ADR-029, only its clause that a further reset during a snapshot always starts a fresh attempt

## Context

An unknown persisted `user_events.event_type` currently fails sync with
retryable `internal`; a missing `conversation_id` fails during wire
conversion. Retrying the unchanged cursor encounters the same row during
either catch-up or live delivery.

ADR-015 defines transactional per-user event allocation. ADR-029 defines
the pre-snapshot reset head and optional wire field. BE-014 requires ordered
streaming; PRO-037 and CE-032 prohibit silently skipping sequence positions.
PRO-014 and CE-038 require tolerance for unknown incoming wire events,
not conversion of uninterpretable database rows into fabricated events.

The server already reads receipt events. ADR-053's readers-before-writers
rollout and rollback restrictions remain binding. Parked/restored events
are specified by ADR-022 but are not yet parsed by this server.

## Decision

Use bounded snapshot recovery when the server encounters an unknown
persisted event type or a row without the conversation pointer required
by the current wire contract. This adds an explicit reset exception to
BE-014; existing retention and ahead-of-head reset behavior remains.

1. Detect either condition before emitting the affected page. Report the
   offending sequence internally; do not skip the row or fabricate an
   `Unknown` wire event. Other storage and decoding failures remain errors.

2. After detection, re-read the authenticated user's committed
   `user_event_counters.last_event_seq` in the page transaction. Use that
   value H as this reset decision's head and require H >= offending sequence.
   ADR-015's counter and event commits guarantee this for valid concurrent
   appends. If the invariant fails, return an error requiring repair;
   never synthesize H with `max(offending_sequence)`. Carry exactly H to
   `sync.reset_required { head: Some(H) }` without another encoding-time read.
   Keep envelope version 1.

3. Apply the same outcome during catch-up and wake-driven live delivery.
   Clear the connection's last-sent position and wake subscription before
   returning the reset frame. Emit no affected-page events or caught-up
   frame, and resume streaming only after a new hello. Log only user ID,
   offending sequence and a fixed reason; exclude raw event strings,
   bodies, tokens and keys.

4. Subject to the attempt limit in item 5, follow ADR-029 and CE-033: retain H before HTTP reads, fetch every
   conversation-list page and the existing latest 50 messages per chat,
   then atomically replace synced state and store exactly H while
   preserving pending sends and the established local-read and optional
   receipt-cursor preservation rules. Never complete a headless reset or
   install an abandoned attempt. Replay events after H idempotently.
   After successful replacement, resume with hello from durable H on the
   same connection as today; pending sends remain gated on completed
   catch-up.

5. Allow at most two snapshot attempts without intervening durable event
   progress, reusing CLI `RESET_MAX_ATTEMPTS = 2`. Count an attempt before
   its first snapshot request, including failed attempts. Keep the budget
   outside per-socket machines across reconnects. Only a normally applied
   contiguous event batch that advances the durable cursor replenishes
   it; snapshot cursor changes, socket connection, refresh, healthy-uptime
   timers and empty caught-up frames do not.

   On a third reset request, start no snapshot and advance no cursor:
   stop automatic sync, preserve credentials, committed state and pending
   sends, and publish the existing `ConnectionFailed` state. Mobile shows
   "Can't connect – Retry"; explicit Retry or lifecycle resume starts a
   fresh driver and budget. CLI retains its reset-loop error and manual
   restart behavior. Update its budget handling to the same definition.

   Reconnect backoff is unchanged and separate from this budget. Keep the
   budget and I/O in the driver; document this recovery contract for
   relay-sync adapters.

6. Preserve ADR-016 receipt semantics: a cumulative recipient-device
   acknowledgement can cover messages older than the snapshot's
   50-message window. It confirms cursor coverage, not download of every
   historical body, and never implies read. A reset response, snapshot
   fetch or hello alone must not create delivery or read receipts.
   Snapshot receipt cursors remain server-reported state under ADR-053;
   do not infer them from H or the loaded message window.

7. This ADR supersedes ADR-029 only where it requires a fresh snapshot
   attempt whenever H expires during a snapshot: that attempt remains
   required while the budget permits it; otherwise automatic sync stops as
   item 5 says. All other ADR-029 decisions remain in force. Exhausting the
   budget is also an explicit exception to CE-033 and PRO-038. After
   acceptance, ADR-029 gets a status link to this ADR and BE-014, CE-033 and
   PRO-038 are updated.

These rules authorize implementation only after owner acceptance.

## Consequences

- **Positive:** A finite unsupported prefix can be crossed using the
  existing reset protocol, with a valid pre-snapshot boundary and bounded
  automatic recovery during both catch-up and live delivery.
- **Negative:** Recovery replaces the local historical cache with the
  latest 50 messages per chat; older history remains available over HTTP.
  Repeated failures stop sync until retry. Snapshot recovery reconstructs
  only state supported by that server's HTTP projection; it cannot
  guarantee preservation of arbitrary future event semantics or repair
  inconsistent counters. It does not relax ADR-053 rollout restrictions.

## Alternatives considered

- **Retry internal indefinitely:** Replays the same failure without
  advancing the cursor.
- **Skip rows or fabricate Unknown events:** Skipping breaks contiguous
  delivery; a generic event loses the original type and cannot represent
  a missing required conversation pointer. Incoming unknown wire events
  still follow PRO-014 and CE-038.
- **Reset without a client bound:** Permits repeated HTTP snapshots,
  including cycles separated by empty catch-up and bad live events.
- **Download all historical bodies before acknowledging:** Changes the
  established bounded snapshot and cursor-based delivery model; not
  required by ADR-016 or ADR-053.

## Revisit when

A new event type has state the existing HTTP snapshot cannot reconstruct,
a non-conversation event must stream, reset-loop failures recur in
production, or delivery must prove individual historical-body persistence.

## Related rules

- `docs/governance/01_decision_governance.md`
  (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-009`–`DEC-013`)
- `docs/governance/04_backend.md`
  (`BE-014`, `BE-015`, `BE-023`–`BE-025`)
- `docs/governance/05_protocol.md`
  (`PRO-012`–`PRO-014`, `PRO-029`, `PRO-030`, `PRO-037`, `PRO-038`)
- `docs/governance/06_client_engine.md`
  (`CE-032`, `CE-033`, `CE-038`, `CE-044`)
- `docs/governance/09_security_privacy.md` (`SEC-001`)
- ADR-015, ADR-016, ADR-022, ADR-029 and ADR-053.
