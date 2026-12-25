# ADR-051: Mailbox Holder Chooses the Password at Verification

- **Status:** Accepted (by the project owner, 2026-12-23); Superseded by [ADR-058](ADR-058-email-code-proof-outside-the-transaction.md) (only "Atomic promotion and retries" steps 1–2 insofar as they require holding locks through code verification and password hashing; the rest stays in force); Superseded by [ADR-060](ADR-060-account-screen-wording.md) (only the two quoted texts that say "handle"; the rest stays in force)
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)
- **Supersedes:** ADR-023, ADR-031 and ADR-050, only in the clauses listed below

## Context

Owner decision (2026-12-23): verification must require a password chosen by the mailbox holder. ADR-050 PH-1 records why: an attacker registers unused victim email E with password P; the victim enters the verification code; retaining P then lets the attacker log in. Email proof alone must never activate the registrant's credential.

The current server `auth/service.rs::verify_email` only consumes the code and marks the email verified. Reset accepts pending accounts and changes their hash without verification. HTTP reset currently validates/hashes its password before code proof. Core `account/mod.rs`, network, bridge `api/account.rs` and CLI pass `{email,code}`; mobile's signup retains the registration password for automatic login, while standalone verification has no password field and both code forms auto-submit. ADR-050 adds the atomic handle claim and proof-gated conflict retry; this decision completes that same promotion boundary, not a separate identity model (DEC-011).

## Decision

**Promoting a pending account requires email-code proof and an explicitly chosen password in the same request; atomically replace the password, claim the handle, verify the email and consume the proof.** No path may promote using a previously stored password, including one set by pending-account reset. Apply this to every existing and future pending row, without a compatibility bypass.

### Request, proof and responses

`POST /v1/auth/verify-email` takes `{email: string, code: string, new_password: string, handle?: string}`. `new_password` is required, never defaulted from registration/reset/storage. Omitted `handle` uses the pending requested handle; supplied handle uses ADR-050's normalization/policy. No password-confirmation field is transmitted. No tokens, sessions, devices or profile are returned.

| Outcome | Response and state |
|---|---|
| Successful atomic promotion | Empty `204`; effects below committed |
| Unknown/deleted email, already verified, missing/expired/used/burned/wrong code | `400 invalid_code`, identical existing body/headers |
| Missing/wrong-typed required field, malformed email/code/handle | `400 invalid_request`, existing fixed body; no account/occupancy query |
| Password outside policy | `400 invalid_request`, same fixed body; no account query, attempt or consumption |
| Correct, live proof and valid password but handle claim loses | `409 handle_taken`, existing fixed body; no promotion/password/revocation changes |

Infrastructure failures retain existing error handling; do not translate them to `invalid_code` or `handle_taken`. Oversized requests use the existing payload-error mapping. Error precedence is request shape and password policy → code proof → handle claim. Policy remains 10–128 Unicode scalars, no composition rule, trimming or normalization. Policy and syntax depend only on the submitted request, never stored state; a policy failure performs no account query and costs no attempt.

For every policy-valid, syntactically valid failed proof, perform exactly one existing Argon2id code verification, real or fixed dummy, and return uniform `invalid_code`, even with an occupied handle. Wrong proof against a live candidate commits the increment and burns at five. No occupancy feedback or password hashing precedes proof. Local policy hints are allowed because they depend only on input. Never add a distinct password error code or original-password comparison.

### Atomic promotion and retries

1. Normalize email, find the nondeleted user, begin transaction and lock user → newest eligible verification code, as ADR-031. Recheck pending/nondeleted state under the user lock. Hold locks through proof and completion; missing/ineligible candidates use dummy verification. Check current expiry after lock waits and code work; expired proof returns `invalid_code` without promotion.
2. After correct proof, hash the policy-valid submitted password with the existing Argon2id pool in `spawn_blocking`. Do not compare to the old hash or require knowledge of P. The choice can equal an earlier password only through explicit user entry; clients must not copy or prefill the registration password. Recheck expiry after hashing; expiry takes precedence over conflict feedback.
3. Establish ADR-050's savepoint and update the selected handle, new password hash and `email_verified_at` under its verified/nondeleted partial unique index. Lock no incumbent or other pending user. Only a violation of that exact index is `handle_taken`; rollback to savepoint, recheck expiry after the index wait and commit unchanged before returning `409` (or `invalid_code` if expired).
4. On a winning claim, consume the verification code, invalidate every other unused verification/reset code for this user, revoke all devices then all sessions using the existing reset path, and recheck expiry immediately before commit. All writes, including invalidations/revocations, commit together or roll back together. Expiry before completion rolls back promotion. A lost response never authorizes replay; re-submission receives `invalid_code` and the user can sign in with the chosen password.
5. After commit kick WebSockets through the existing reset path, `kick_user` on the in-process registry. Publish user-revocation control as separately required by SEC-011/012. Revocation is defensive for historical anomalous pending rows; normally pending accounts have no sessions/devices. Storage authorization rejects their revoked credentials even if notification fails. No automatic login is part of this transaction.

Wrong attempts are committed before any savepoint; genuine storage/hash failures roll back incomplete success. Concurrent correct verifies produce one `204`; a second sees verified/consumed proof. Login keeps ADR-050's verified/nondeleted-only selection and rechecks the password hash under the user lock, so pre-promotion credentials cannot race through promotion.

On `409`, mobile retains email, code and the newly entered password in screen memory and asks for another handle; the CLI exits and reads the password again on the next run. Every retry resubmits **all four values**, checks proof again and hashes that request's password only after proof/policy. Nothing saves the losing hash, renews expiry, resets attempts or grants a proof token. A different password on retry replaces the earlier choice only if that retry commits. After expiry/burn/resend, discard the old code and offer resend; cancellation/disposal clears secrets.

### Registration, resend and reset

Keep required registration `{handle,email,password}` and its current password policy/hash column: it is a provisional credential, never a promotion credential. Preserve ADR-050's occupancy-before-email branching, uniform duplicate-email `202`, no duplicate mail/mutation, and equal password-plus-code hashing on new/duplicate-email paths after a free-handle observation. Hash off async workers, before opening the creation transaction. Occupied-handle handling remains independent of email existence.

Dropping the registration password would remove one Argon2 hash/request and one signup step, but also breaks old registration clients/servers, requires changing non-null credential storage or inventing an unusable placeholder, and expands the already breaking cutover. Keeping it accepts redundant entry and hashing to minimize schema/API change; it is not a security factor for promotion. Never skip duplicate-email hash work or hash only for new emails: that would add a timing distinction. Equal work does not promise equal network/DB/SMTP latency; measure distributions.

Resend remains purpose-specific, uniform `202` after admission, pending/nondeleted only, 60 s spacing and five codes/rolling hour/user/purpose. It burns older verification codes, not passwords; it never promotes or transfers password choice. Registration duplicates cannot refresh proof/counters. Keep 30-minute verification/15-minute reset lifetimes, five wrong guesses/code and newest-only semantics.

Reset-request remains uniform `202`, eligible for nondeleted pending **and** verified users under the same purpose limits. Reset-confirm keeps `{email,code,new_password}`, policy validation before proof and `204`/uniform code errors; move password hashing after correct live proof, off async workers, and recheck expiry immediately before commit, rolling back if expired. A correct reset atomically consumes its reset code, replaces the hash and revokes devices/sessions, but **never** sets verification, claims a handle or issues a session. Existing verification codes remain usable only with another explicit password choice. Its `204` must not disclose whether the user is pending.

User locking serializes reset/verify/resend: reset before verification changes only the provisional hash; verification still requires and installs its own password. Verification before confirmation invalidates all pre-promotion reset codes, so a delayed reset cannot overwrite the mailbox holder's final choice. A fresh reset issued after promotion is ordinary mailbox-authorized recovery. Cross-purpose codes cannot substitute for each other. Do not offer a reset-success shortcut that skips verification/password entry or automatically signs in a pending account.

### Bounds and client behavior

Keep existing limits unchanged, including SEC-019's five registrations/hour/IP, SEC-018's ten login attempts/15 minutes/`(handle,IP)` and ADR-047 delays, identically for pending/absent failures. Password hashing happens only after correct live proof, so a failed verification guess costs what it costs today; reset failures no longer incur the earlier password hash. Broader code-endpoint admission limits require their own ADR. Keep existing email delivery/shutdown and committed wrong-guess accounting.

Both mobile signup-code and standalone verification add a blank “Choose your password” field, existing length hints and accessible show/hide control. Clear registration password after `202`; never retain it for verification/login. Code completion/paste moves focus to password and **does not submit**. An explicit “Verify email and set password” action submits both. Explain: “Choose the password you will use to sign in. This replaces any password entered before email verification.” Show “Your handle is secured only after verification.”

Signup verification always sends its selected handle, including on the first attempt, because duplicate-email registration can leave a different stored handle. After signup verification, existing automatic login may use only this request's password and sent handle; clear secrets after the attempt, fall back to sign-in on failure. Standalone verification returns to sign-in with “Email verified. Sign in with the password you just chose.” Since omitted-handle `204` returns no handle, standalone verification does not guess one for automatic login. On `409` show “That handle is taken. Choose another; your password will be set when verification succeeds.” Keep code/password only locally during that retry, never in provider state, URLs, secure storage, logs or analytics.

Sign-in always offers code entry/resend independently of login outcome. Reset success uses account-independent copy: “Password updated. If you haven't verified your email, enter a verification code and choose your sign-in password to finish.” Offer verification to everyone; never probe state. Verify mail retains code/expiry/no links and adds: “Finish by choosing your password in Relay. If you didn't start this signup, ignore this email. Never share this code.” Update CLI hint/help: `relay verify --email <e> <code> [--handle <replacement>]`, reading the new password from stdin each invocation, never a password argument or printed request. CLI retry explicitly asks for it again; no on-disk retry cache.

### Existing rows and the single ADR-050 cutover

No extra schema change or pending-row backfill is needed: the existing hash is overwritten only on successful promotion. Preserve pending IDs, email, requested handle, hashes and all code expiry/attempt/used state through ADR-050's forward migration. No grandfathering, deleting/recreating rows, implicit verification, code renewal or password exemption after reset. Expired codes need resend. Verified accounts keep their credentials; deleted tombstones remain ineligible and ADR-022's deletion/attribution is unchanged. This prevents future pending-account promotion abuse; it does not retroactively identify previously compromised verified accounts.

Fold this into **the same client C and single server/schema cutover as ADR-050**, not a follow-up deployment. C supports required password/optional handle, retries and generic recovery on both installations (owner phone and every used Mac executable). Old servers ignore unknown `new_password`: accepting `204` there would silently retain P. Therefore close live auth admission and drain auth/email tasks **before installing C**, and keep auth unavailable until the combined new server is running and smoke-tested. Old-server compatibility tests are isolated tests only; they must demonstrate this unsafe old acceptance, never present it as safe password replacement. No production fallback, version probing or retry without `new_password` is permitted.

Record installed builds/revisions, server revision and confirmation of exactly those installations as ADR-050 requires. Exercise C with both server versions in isolated tests, then apply ADR-050's migration/start the combined server once; test both installed clients before reopening. Old clients' missing password fails `invalid_request` on the new server. Missing evidence/additional installations postpones reopening, not the password invariant. Repair forward with auth unavailable on failure; never roll back to the vulnerable server. Retain ADR-050's bounded DEC-009 exception to BE-042, fresh/N-1-schema migration tests and PRO-015 WebSocket-only interpretation; no new WebSocket version or HTTP compatibility mode. This ADR authorizes implementation/cutover.

### Superseded clauses and implementation reach

The predecessors' status metadata links here; their Decision text is unchanged (DEC-012). ADR-050's partial supersession chain remains; nothing revives link tokens or old lifetimes.

| Record / clauses replaced | Replacement; everything else retained |
|---|---|
| ADR-023 verification activates registration credential | Promotion requires explicit password replacement; identity/password/email/transport policies retained |
| ADR-031 right-proof verify transaction and verify HTTP/client signatures | Required `new_password`, atomic claim/hash/promotion/consumption/revocation and reset-code invalidation |
| ADR-031 verification client/mail copy | Explicit password choice and updated CLI hint/copy above; code format/storage/lifetimes/limits retained |
| ADR-050 pending password preservation, conflict retry, PH-1 deferral and associated test expectations | Mandatory atomic replacement and password on every retry; PH-1 remedy decided here |
| ADR-050 client-first sequence and pending hash retention | One combined cutover with earlier auth closure; hashes preserved during migration but replaced at promotion |

Implementation must reach server auth service/ports, user password/claim transaction and code invalidation repositories, HTTP extraction/errors/revocation; protocol request types/redacted Debug and fixtures/error docs; network/core ports/account calls; bridge API with regenerated bindings via codegen; CLI args/stdin/help/tests; mobile repositories/controllers/both verification screens/signup auto-login/reset copy/localizations; plain-text mail; doubles, PostgreSQL/HTTP/concurrency/client tests and deployment runbook/evidence. Refresh SQLx metadata for changed queries. Add no endpoint, dependency, second pending store or availability check.

### Required implementation evidence

Use captured test mail, deterministic clocks/barriers and real PostgreSQL constraints; no real credentials/PII in evidence. The regression must exercise HTTP and clients, not merely call a hash setter:

1. Attacker registers free H with victim's unused E and attacker password P; `202`, pending row/code sent only to E. Attacker login with P fails uniformly with absent handles and creates no session/device.
2. Victim opens standalone verification on another client, enters E, mailed code and independently chosen Q (different from P). Assert the screen starts with a blank password and code completion cannot submit. Submit; `204` atomically installs Q/claims H/verifies/burns code, creates no session/device and revokes any seeded stale credentials.
3. Attacker login with P fails `401 invalid_credentials`; Q succeeds via normal login, using the final claimed handle. Reusing the code, omitting password, supplying reset proof as verification or retrying the old client cannot restore P.
4. Repeat with H taken between registration and verification: correct proof/Q gets `409`; old hash/state/code budget unchanged. Retry with free J and Q, then with a changed choice R in a separate run; only the committed request's password authenticates, never P or a losing retry's password.
5. Repeat for an existing pending row created before cutover and for pending reset P→R before victim verification: reset `204` leaves pending/unclaimed; P/R cannot log in; verification still requires Q. Verify with Q then submit an outstanding pre-promotion reset code: `invalid_code`, Q unchanged. Race both orderings and new reset issuance; only post-promotion-issued reset proof can subsequently change Q.

Also require:

- Proof/error matrix: absent/deleted/verified, wrong/missing/expired/used/burned code × empty/9/10/128/129-scalar/multibyte password × free/taken handle. Policy failures return `invalid_request` without account queries or attempts. With valid policy, failed proofs have identical body/headers and exactly one real/dummy check, no password hash/occupancy query. Missing/non-string fields fail independently of account state. Check the same policy ordering on reset.
- Atomic rollback/faults at each write/hash/commit; expiry while waiting for user/code/index/hash; conflict retry→wrong guesses→burn/resend retains original budgets. Two correct verifies yield one success; ten wrong concurrent guesses burn at attempts ≤5; two different users claiming H give one `204`, one reusable-proof `409`; five resends issue one code. Mixed reset/verify/resend completes without deadlock within ADR-031's five-second harness bound; login paused before lock cannot accept a superseded hash.
- Revoked device slots are freed, old access/refresh and live WebSockets lose access through existing revocation paths, including notification failure. Verified reset remains functional, pending reset never promotes, cross-purpose replay fails, deleted users/ADR-022 handle reuse remain safe.
- Retain ADR-050's full two-email-world oracle/concurrency tests, updating every successful verify to send its own chosen password; registration duplicate/new hash counts and failures/delays stay equal. Measure failure timing distributions separately, without claiming exact wall-clock equality.
- Check existing limits and delivery shutdown, no uncommitted failure accounting, and password hashing only after proof on verify and reset; calibrate existing Argon2 cost on target hardware (SEC-002).
- Test duplicate-email signup with a different stored handle: the first verification request sends the selected handle and automatic login uses that sent handle.
- Shared fixtures, core/network/bridge/CLI stdin contract tests; mobile signup/standalone/password validation/conflict retry/resend/disposal/autofill/accessibility and auto-login with Q/final handle only; reset copy/route tests. No secret in diagnostics or persisted retry state. Test C/old-server unsafe-field-ignore explicitly, C/new-server safe promotion, old-client rejection, preserved pre-cutover pending rows/codes and fresh/N-1 migration; smoke both installations during maintenance.

## Consequences

- **Positive:** Mailbox proof activates only the password explicitly chosen at verification; attacker-supplied registration or pending-reset passwords cannot survive promotion. Claim conflicts and existing pending rows use one transaction/lifecycle.
- **Negative:** Registration hashing/entry is redundant, verification gains a password field and another hash, and locks last longer. Purpose invalidation can require a fresh reset code; maintenance covers client installation. This closes PH-1's retained-password path, not stolen mailbox/code, phishing, a deliberately shared password or past verified-account compromise.

## Alternatives considered

- **Confirm the original password at verification:** Requires mailbox holder knowledge of attacker-chosen P or encourages obtaining it from the attacker; still approves a credential known to that attacker. Fails the owner requirement.
- **Keep current flow with a warning:** A warning cannot prevent a victim from completing unsolicited signup or remove P; PH-1 remains exploitable.
- **Drop registration password now:** Cleaner eventual UX and one fewer hash, but unnecessary schema/old-server/client changes for this remedy; retaining provisional hashing keeps duplicate-email work equal and bounds scope.
- **Separate verify then password-reset, or optional password on verify:** Leaves an interval or legacy path where P authenticates; failures between steps violate atomic ownership. Treating pending reset as verification likewise bypasses the handle/password promotion boundary.

## Revisit when

Before expanding beyond ADR-050's two installations; on measured timing disclosure or hashing/lock saturation; at G8's recovery/privacy review. Reconsider removing provisional registration passwords only with a separately accepted migration/compatibility decision.

## Related rules

- `docs/governance/01_decision_governance.md` (DEC-001–013, especially DEC-009/011/012)
- `docs/governance/04_backend.md` (BE-030–032, BE-035, BE-040–043); `05_protocol.md` (PRO-001–005, PRO-014/015)
- `docs/governance/09_security_privacy.md` (SEC-001–003, SEC-011/012, SEC-018/019, SEC-031/037/048)
- `docs/governance/08_ui_design_and_decisions.md` (UID-034/043/044); `10_testing_quality.md` (TST); `13_workflow.md` (WF-010/013/014/025/026/031–034)
- ADR-022; ADR-023; ADR-031; ADR-047; ADR-050 (PH-1 and client-first cutover)
