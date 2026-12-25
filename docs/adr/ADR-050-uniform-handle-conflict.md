# ADR-050: Claim Handles Only at Email Verification

- **Status:** Superseded by [ADR-051](ADR-051-mailbox-holder-password-at-verification.md) (listed clauses only; the rest stays in force); Superseded by [ADR-058](ADR-058-email-code-proof-outside-the-transaction.md) (only the "Verification and conflict recovery" requirement to check proof under the user-then-code locks; the rest stays in force); Superseded by [ADR-060](ADR-060-account-screen-wording.md) (only the two quoted sign-in labels and the word "handle" in shown texts; the rest stays in force)
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)
- **Supersedes:** ADR-023 and ADR-031, only in the clauses listed below

## Context

Finding **F-1b-1**: register fresh handle H with target email E, then H with a
fresh attacker-controlled mailbox A. Today the second request returns `409` if E
was new, but `202` plus a code to A if E existed. Correct-password login also
returns `403 email_not_verified` for pending H versus `401 invalid_credentials`
for absent H. All three round-1 reviews reject uniform registration `202` with
conflict mail: that merely moves the oracle into A's mailbox.

The cause is global `users.handle` uniqueness: only a new email reserves H.
ADR-023 specifies that uniqueness and immediate handle conflict; ADR-031 retains
registration semantics and defines email-code transactions. SEC-003 governs login
uniformity, not every enumeration channel; registration/reset privacy comes from
ADR-023 and code-failure uniformity from ADR-031. Rate limits reduce probing, not
the information in a successful probe. The owner states that the only installed
Relay clients are the owner's phone and this Mac.

## Decision

**Handles are exclusive among verified, nondeleted users; email verification atomically
claims the handle.** Keep pending registrations in `users`, with existing unique
`lower(email)`, password hashes and `email_codes`; add no pending store or dummy
reservations.

### Identity and observable behavior

Replace global handle uniqueness with a partial unique index on `users(handle)`:
`WHERE email_verified_at IS NOT NULL AND deleted_at IS NULL`. Multiple pending
rows may share H, including with a verified owner or historical deleted rows.
All handle queries must choose their intended population; no arbitrary first
pending row may supply login credentials or a public identity.

Deletion releases H, as Accepted ADR-022 and SEC-037 already require; neither is
amended. Historical deleted rows are outside the index regardless of their
verification marker or stored handle, so they cannot block reuse. Public lookup
already filters verified/nondeleted rows (`postgres/users.rs::find_public_by_handle`);
conversation history joins by user ID (`postgres/conversations.rs`), not handle.
ADR-027 defers "Deleted user" rendering to Increment 3: it must use the deleted
user's ID/state, never handle uniqueness or a lookup that could return H's new owner.

For syntactically valid, admitted registration requests:

1. After validation and IP admission, check handle occupancy using exactly the
   index population, `email_verified_at IS NOT NULL AND deleted_at IS NULL`,
   **before any email-existence branch**. Occupied H returns the same
   `409 handle_taken`, body and headers for new or existing E, including when both
   conflict. Send nothing and mutate neither account nor code state.
2. Otherwise return `202`. New E creates a pending user and ordinary verification
   code; existing E, including pending/deleted and case-equivalent email, changes
   nothing and sends nothing. Never send conflict emails. Keep the same password
   and code hashing work on the new/duplicate-email paths, off async workers.
3. The occupancy read is an observation, not a reservation: a later verified claim
   may win before this request completes. Do not add an email-dependent recheck.
   Duplicate-email insert races still produce `202`, one row and at most one code
   delivery. Validation, admission `429` and genuine infrastructure failures retain
   their handling; count duplicate and handle-conflicting requests in SEC-019's
   five registrations/hour/IP budget before branching.

Login selects only verified, nondeleted users **before selecting a password hash**.
An unverified row is never a credential candidate, even with its correct password.
A handle with only pending rows follows the unknown-handle path: one dummy password
verification, `401 invalid_credentials`, identical body/headers, no successful-password
transaction, device or session. If H also has a verified owner, only that owner's
credentials can authenticate; pending rows cannot change the result.
Wrong passwords for verified users keep normal hash verification and the same
failure response. Apply SEC-018 and ADR-047 identically: all admitted attempts count
against 10/15 minutes per `(handle, IP)`; pending/absent credential failures advance
the same delay streak and produce the same subsequent `429`/`Retry-After` behavior.
No `403 email_not_verified` login outcome remains.

Clients always offer "Enter email code" / "Send a new code" from sign-in, independent
of login's response; ask for the email locally. Registration `202` also opens code
entry. Explain that the handle is secured only after verification. Never infer or
request account state to decide whether to display recovery. Authenticated handle
lookup remains verified/nondeleted only (`404` for pending/absent/deleted;
unauthenticated `401`); a verified owner of H is returned even if pending rows share H.

### Verification and conflict recovery

`POST /v1/auth/verify-email` accepts `{email, code, handle?}`. Omitted `handle` uses
the pending row's requested handle; a supplied value is an optional replacement,
validated/normalized by the existing handle policy. Syntax failures remain
`400 invalid_request`; syntax validation must not consult occupancy.

- Under ADR-031's user-then-code locks, check proof before handle occupancy, even
  when the requested handle is visibly taken. Preserve its failure handling
  (retained below); no savepoint or conflict handling may undo wrong-proof accounting.
- Only after correct proof, establish a savepoint and attempt the selected-handle
  update plus `email_verified_at` assignment under the unique index. Success burns
  the code and commits all three effects atomically, then returns `204`.
  Recheck expiry after lock/claim waits; expiry before completing the claim rolls
  it back and returns `invalid_code`.
- A violation of **this handle index only** rolls back the claim to the savepoint.
  Recheck the code’s expiry using the current time after the wait: if expired,
  commit the otherwise unchanged transaction and return `400 invalid_code`;
  otherwise commit it and return `409 handle_taken`.
  The pending handle, password and verification state stay unchanged. The code is
  neither consumed nor charged a wrong guess: it stays valid only for its original
  remaining expiry/attempt budget, until replaced by resend or successfully used.
  Other storage failures remain errors, never disguised as handle conflicts.
- The client retains email/code in memory and asks for another handle; CLI adds
  `relay verify --email <e> <code> --handle <replacement>`. Each retry supplies and
  revalidates the same proof; no proof token, availability route or login-state
  signal is added. Retrying does not renew expiry, clear attempts or bypass the
  bounded hashing pool. After expiry/burn, offer resend under existing limits.

Across different users claiming H, the unique index arbitrates: one committed
claim wins; losers with correct, still-valid codes get `409` and can retry another
handle. Never lock the incumbent user or a second pending user: row lock order
remains user → code → index claim. Resetting a pending password neither verifies
it nor reserves H. Registration/retries cannot recreate rows, reset counters or
transfer proof state across users. Keep request, hash-worker and delivery bounds.

### Pre-hijack risk and named owner follow-up

**PH-1 — mailbox holder's password choice.** ADR-031 already permits an attacker
to register a victim's unused email with attacker password P: if the victim enters
the mailed verification code, the attacker can then log in with P. This proposal
retains that password and therefore retains the takeover sequence. Releasing
pending handles removes handle squatting but permits more pending registrations
sharing a handle. The takeover mechanism is unchanged; its initiation surface is
broader, so this aspect gets worse. Handle release provides no password-ownership
protection. Do not describe email proof as password approval.

Record this as a separate owner follow-up, deferred for this owner-only cutover:
**Should verification require a new password chosen by the mailbox holder?**
Recommend yes, in a separate Proposed ADR before any external tester rollout,
binding password replacement to email proof and atomic promotion and covering
existing pending accounts and reset/verify ordering. The remedy is not decided or
implemented here; this proposal explicitly retains the known risk. Unsolicited
code copy must tell recipients to ignore it and never complete an unfamiliar signup.

### Supersession and migration

ADR-023 and ADR-031 are marked `Superseded by ADR-050` with links
here and an explicit **listed clauses only** qualification, preserving their
Accepted Decision text (DEC-012). This follows ADR-022's partial supersession of
ADR-019: the prior status names the replacement, whose table preserves unaffected
clauses. ADR-031 is not wholly replaced; preserve ADR-023's `Amended by: ADR-031`
link and its code-over-token amendment. Nothing revives ADR-023's links, tokens or
old lifetimes. Neither record's Decision text is edited. Clause coverage:

| Record / clause | Replaced here | Retained here |
|---|---|---|
| ADR-023 identity; handle policy | Global handle uniqueness → verified/nondeleted only | Handle + password + verified email; 3–32 ASCII `[a-z0-9_]`, lowercase |
| ADR-023 email; password; transport | None | Stored email/basic syntax, unique `lower(email)`, email privacy; 10–128 Unicode scalar password/no composition rules; SMTP/lettre `EmailSender`, Mailpit locally (ADR-024) |
| ADR-023 verification flow | Handle reservation/duplicate-handle rule → verified/nondeleted occupancy checked first; claim at verification | Pending `users` creation; duplicate-email `202` with no mail/mutation; verified email required for login |
| ADR-023 reset; tokens/link lifetimes | No new change: ADR-031 already replaced links, token storage and 24-hour/1-hour lifetimes | Uniform reset request, new hash and all-session revocation; ADR-031's code replacements continue |
| ADR-031 Codes: format/storage/lifetimes/attempts/failure/resend limits | Right-proof verify claim/burn rule and universal code-endpoint no-enumeration claim → proof-gated handle conflict | Uniform six-digit OS-CSPRNG generation, Argon2id/`email_codes` schema, unused `email_tokens`, 30-/15-minute lifetimes, newest-only; five wrong guesses burn; constant-time comparison; uniform `400 invalid_code` for unknown/deleted users, already-verified users on verify, or missing/expired/used/burned/wrong proof; dummy work without a candidate; 60 s spacing and five codes/rolling hour/user/purpose |
| ADR-031 Atomicity, including concurrency requirements | Correct verify consumes immediately → consume only on successful handle claim; correct collision keeps code | Normalized-email lookup, user-then-newest-eligible-code locks, transactional issue/resend/reset, committed wrong attempts, one successful consumption, resend/verify serialization; tests: 10 parallel wrong verifies burn at ≤5, two correct verifies yield one `204`, five simultaneous resends yield one code, mixed resend/verify/reset completes within 5 s without deadlock |
| ADR-031 HTTP surface/error catalogue | Register's “unchanged” semantics; verify `{email,code}` and only `204`/`400` outcomes → optional handle and post-proof `409` | Existing paths; `invalid_code` and syntax errors; verification issues no sessions/tokens; resend uniform `202`, eligible only for nondeleted pending users; reset request uniform `202`, eligible for nondeleted users including pending, confirm `204`/uniform `400`; ordinary purpose-specific mail only to E, no handle feedback; bearer `/me` response and `401`; `invalid_token` on refresh/sessions |
| ADR-031 Clients | Verify engine/bridge signature and CLI gain optional handle; recovery no longer depends on login `403` | Resend/forgot/reset/me commands; cached `Me` in `settings`, refresh/change-stream behavior and clear on sign-out |
| ADR-031 Device-slot recovery; Emails | Verify copy gains handle-not-secured and unsolicited-signup guidance | All-device/session reset revocation and WS kicks, own-device logout, device-limit copy/test; plain-text code subject/body, expiries/CLI hint, no links, retained base-URL config, redacted delivery failures/no code logs |

The partial index is an explicit **DEC-009 deviation from `prj-docs/03_technology_stack.md`
§4's `users.handle UNIQUE` schema**. Do not edit that source or applied migrations.
Append one forward-only migration under `server/relay-server/migrations/` (BE-040/041):
in a transaction, lock `users` against concurrent writers, create the partial index
with exactly the predicate above, then drop the global constraint. Audit foreign
keys, handle-uniqueness assumptions and verified/nondeleted duplicates first;
abort on incompatible historical data rather than guessing ownership or deleting
rows. Keep IDs, emails, hashes, references, verified identities and every code's
attempts/expiry/used state intact. Deleted
rows need no handle/verification-marker backfill: exclusion releases any historical
handle still stored, without rewriting IDs or reassigning conversation/message
references. Reuse must not change their "Deleted user" attribution. Existing
unverified rows simply lose their reservations and use the same verification/retry
flow; expired codes still need resend. Do not delete/recreate pending users, backfill
verification or renew codes. Pending-row retention is unchanged; expiry of a code
does not delete its user. Refresh SQLx metadata and error/index-name mapping.

### Client-first HTTP cutover

PRO-015's declared scope is the **WebSocket envelope**, as is its source in doc 03
§3; its envelope version bump and N/N-1 window do not negotiate these HTTP routes.
This ADR explicitly governs the breaking HTTP behavior. No WebSocket semantics or
version change; no old HTTP route or oracle-preserving compatibility mode.

1. Ship client C first, supporting optional-handle verification, `409` retry,
   generic sign-in code recovery, and old/new server outcomes during transition.
   Update the phone and every Mac executable used (CLI/mobile as applicable).
   Record actual installed build/version and source revision for each, plus current
   server revision, in deployment evidence; no revisions are asserted by this ADR.
   Confirm both installations run C and no other installs exist before switching.
2. Exercise C against old and new servers, then briefly stop/drain the old server
   and in-flight auth/email tasks. Apply the forward migration and start the new
   server; smoke-test both installations before reopening normal use. Missing
   installation evidence or an additional client postpones cutover. No arbitrary
   14-day window is needed for two directly updated installations.
3. Old clients are unsupported after cutover; install C to recover. Do not roll back
   to the oracle-bearing server or restore global uniqueness after pending handles
   diverge. On failure keep auth unavailable and repair forward, preserving data.

This is a **one-cutover DEC-009 exception to BE-042's N-1 schema compatibility and
two-release expand/contract requirement**: old handle lookups assume uniqueness
and cannot safely coexist with this schema. Client-first installation does not
make old server binaries compatible. Acceptance authorizes this bounded
in-place deployment; no waiver is recorded. Fresh/N-1-schema forward migration
tests (BE-043/TST-037) remain required. Broader deployments require a new rollout
decision; reconcile the changed governance wording before the next gate (DEC-013).

## Consequences

- **Positive:** Pending state no longer reserves H, so the second registration,
  login, A's mailbox and A's proof/claim opportunity do not disclose whether E was
  new. Verified-handle conflicts remain immediate; no separate pending store.
- **Negative:** A requested handle can be lost before verification. Clients need
  handle retry. Pending rows and the pre-hijack risk persist. This closes the
  specified state oracle, not all timing or historical-identity disclosure.
- **Implementation reach after acceptance:** users repository/ports and every
  handle lookup/login caller; auth service, transactions, HTTP routes/limits/error
  catalogue; appended migration and SQLx metadata; protocol request/fixtures;
  network/core ports, bridge API (codegen only), CLI; mobile repositories,
  controllers/screens/localizations; ordinary verification mail copy; unit doubles,
  PostgreSQL/HTTP/account/client tests and deployment evidence/runbook. Existing
  account-deletion attribution must survive handle reuse. Use `security`, `migration`,
  `compat` and explicit compatibility notes where required (WF-010/PRO-005).

### Required implementation evidence (not claimed by this ADR)

Use service/HTTP tests and real PostgreSQL constraints/transactions, with captured
local mail and deterministic clocks/barriers; measure timing separately. Test the
complete sequence with E absent versus already pending, verified or deleted,
including case-equivalent E and normalized H. Use fresh H/A, passwords P/Q and an
independent authenticated lookup account; no one proves E during the base probe.

| Sequence, in both email worlds | Required observation |
|---|---|
| Register `(H,E,P)` | `202`; only new E gets a pending row/code to E; existing E unchanged |
| Login `(H,P)`; lookup H before second register | `401 invalid_credentials` with same work/delay accounting; authenticated `404` |
| Register `(H,A,Q)` | `202` and the same ordinary verification mail to A in both worlds; no conflict mail |
| Login H with P and Q; lookup H | Same failure accounting; still `404`, even with two pending H rows |
| Resend A after cooldown; reset-request A | `202`; same eligible purpose-specific messages to A in both worlds; capture subject/body and synchronize sender completion |
| Resend/reset E | `202`; eligible mail only to E, never A; no observable H change or code renewal beyond existing purpose rules |
| Reset-confirm A; verify A using its newest code | Reset `204` changes only A's password/revokes devices; verification `204` claims H in both worlds; lookup now returns A, login accepts its current password |
| Repeat verify / invalid proof with occupied H | Same `400 invalid_code` for used/absent/wrong/expired/burned proof; never pre-proof `409` |

Also require:

- Reverse/interleave registration, resend, reset and login order; pending records
  sharing a verified H must not shadow its login or lookup. Test verified/nondeleted
  H against new/existing E, both conflicts and case variants: identical `409`, no
  mail/mutation. Repeat after cooldown, hourly limits and code expiry; retry cannot
  reset counters. Test unauthenticated lookup and bearer `/me` protections.
- Race registrations for the same email and for H with different emails; verify
  occupancy checks precede email branches. Race register against a verified claim:
  `202` before occupancy is observed or `409` afterward, never an email-based result.
  Race two users' correct proofs for H: exactly one `204`, one `409`, losing code
  usable for a free replacement with original expiry/attempts. Conflict → wrong
  guesses → replacement must retain counts/burn; conflict → resend/expiry invalidates
  old proof. No post-proof conflict email. Deleted rows cannot log in or appear in
  lookup; deletion releases H for a new claim. Race deletion/claim and test reuse
  with historical deleted rows: lookup returns the new owner while old conversations
  and messages keep their IDs and "Deleted user" attribution. Alongside the retained
  ADR-031 concurrency tests, add competing replacement handles,
  transaction failures, correct-code collision savepoint recovery, expiry during an
  index wait ending in collision (`400 invalid_code`), and crash/retry:
  no lost failure counts, partial claim or double consumption.
- Fresh and N-1 migration preserve pending/deleted rows, references and active code
  state, exclude historical deleted rows from occupancy and allow handle reuse;
  old clients' forced upgrade, recorded C installs, C against both servers, mobile/
  CLI conflict retry, always-visible recovery, mail delay/failure, redaction and
  forward-repair rehearsal. Reproduce PH-1 and mailbox-owner reset recovery as known
  risk evidence; do not claim the takeover is fixed.
- Count expensive operations; compare HTTP status/body/headers, limiter counters,
  deliveries and database effects before/after each sequence. Measure registration,
  login, resend, reset and proof latency distributions (sample size, environment,
  p50/p95/p99 and spread) across absent/pending/verified/deleted cases under matched
  admitted workloads, including delivery delay and concurrency. Investigate stable
  state-correlated differences. Equal Argon2 work is not proof of equal timing;
  **no perfect timing equality is claimed**. Delivery absence alone is not evidence
  without controlled sender completion; test suppression/failure separately.

## Alternatives considered

- **(a) Uniform `202` while pending H remains reserved, with mailbox/after-proof
  feedback:** E new makes A receive conflict feedback (or fail its eventual claim),
  E existing makes A receive a code and claim opportunity. Moving the distinction
  to a mailbox the attacker controls preserves F-1b-1. Login still leaks unless
  independently fixed; uniform HTTP status alone fails.
- **(b) Reserve H even when E exists:** Dummy reservations can equalize the immediate
  `409`, but real pending/dummy login differs, and unequal expiry, resend/reset
  renewal or promotion recreates the oracle. A complete matching lifecycle adds
  reservation storage/cleanup and squatting without being needed here.
- **(c) Keep/document current behavior:** The second register gives `409` versus
  `202` plus mail, and login gives `403` versus `401`. Five/hour/IP throttles but
  cannot remove deterministic membership disclosure; this is not a privacy fix.

## Revisit when

Before any external tester rollout, resolve PH-1 and re-evaluate the two-install
cutover assumption. Revisit on a new account-state signal, measurable timing signal,
retention/abuse pressure or expanded client population; at G8 review
pre-hijack/recovery privacy.

## Related rules

- `docs/governance/01_decision_governance.md` (DEC-001–004, DEC-009, DEC-011–013)
- `docs/governance/04_backend.md` (BE-030, BE-035, BE-040–043)
- `docs/governance/05_protocol.md` (PRO-005, PRO-015)
- `docs/governance/09_security_privacy.md` (SEC-001–003, SEC-018/019, SEC-048)
- `docs/governance/10_testing_quality.md` (TST-003–006, TST-009, TST-020/021, TST-037)
- `docs/governance/13_workflow.md` (WF-010, WF-025/026, WF-031–034)
- ADR-022; ADR-023; ADR-024; ADR-031; ADR-047
