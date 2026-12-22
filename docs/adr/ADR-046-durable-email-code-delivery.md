# ADR-046: Durable Email Code Delivery

- **Status:** Proposed
- **Date:** 2026-12-22
- **Deciders:** project owner

## Context

F-P0-1 exposes a gap between committing an authentication code and delivering its email. Root-cause analysis on 2026-12-22 (bug F-P0-1, found in the `docs/qa/device-run-2026-12-22.md` CLI baseline) distinguishes a possible cancellation failure from proof of a particular SMTP outcome. Evidence in this worktree:

- `server/relay-server/src/modules/auth/service.rs:197` issues the registration code; `:202` commits, and `:206` awaits `send` inside the request future. `:270` awaits the email port. Dropping that future can interrupt delivery after the user and code exist. SMTP may already have accepted the message: interruption does not prove it was never sent.
- `server/relay-server/src/modules/auth/service.rs:439` and `:671` issue resend and reset codes, then commit before calling `send_background` at `:450` and `:682`. These sends already survive request cancellation **after spawning**. Cancellation between commit and spawn, including at the task-mutex await at `:293`, still loses delivery intent.
- `server/relay-server/src/modules/auth/service.rs:44` bounds delivery concurrency at 32; `:287` drops delivery when no permit is available. The test at `:1837` explicitly demonstrates a committed, valid reset code without a corresponding send under saturation. Shutdown at `:326` drains for five seconds, then cancels outstanding sends. A crash loses all in-memory work.
- `server/relay-server/src/modules/auth/service.rs:239` checks the resend window before issuance. The committed row counts toward the 60-second cooldown and five-per-hour limit even if no email arrives. `crates/relay-network/src/lib.rs:70` documents a ten-second client timeout; a client timeout or disconnect alone does not establish that the server request future was dropped.

ADR-024 already authorizes SMTP through `EmailSender`. **The interim narrow fix—registration uses the existing tracked sender, as resend and reset already do—needs no new ADR.** It follows BE-031 task ownership and reduces request-cancellation exposure once spawned, while retaining commit-to-spawn, saturation, shutdown and crash gaps. This ADR covers only durability beyond that mitigation; this document implements neither change.

ADR-007 supplies the transactional outbox pattern for message wake-ups and push jobs, with small pointer payloads, retry and dead-letter handling. It does not authorize recoverable authentication credentials in that outbox. ADR-031 stores only an Argon2id verifier in `email_codes` (`server/relay-server/migrations/0003_email_codes.sql:3`); that verifier is not delivery material. ADR-031 also fixes code lifetimes (30 minutes for verification, 15 for reset), latest-code validity, attempt limits, lock ordering and enumeration-safe responses. ADR-034 preserves issued rows for 24 hours with hourly pruning so cleanup cannot change the rolling one-hour issuance limit.

## Decision

**Recommendation for owner acceptance:** use a dedicated PostgreSQL transactional email outbox owned by auth, with separately protected, short-lived recoverable code material and a tracked worker using ADR-024's existing `EmailSender`. This extends the ADR-007 pattern without putting credentials in `outbox_events` or changing its pointer-only contract. This remains a proposal under DEC-001; production code, migrations and dependencies must await acceptance.

### Atomic issuance and protected material

- Registration, verification resend and password-reset request insert one delivery job in the **same transaction** that burns older codes and inserts the new `email_codes` row. Persist job/code identity, user and purpose, original expiry, scheduling/attempt state and protected code material. A rollback leaves neither code nor delivery job; failure to persist the job cannot be treated as successful issuance. Polling the database recovers work without relying on a post-commit spawn or wake-up.
- Keep `email_codes.code_hash` as ADR-031's Argon2id verifier. Store no plaintext code, rendered subject/body or recipient address in the job; resolve the recipient through the user record at dispatch. Protect the recoverable code with authenticated encryption from an established library, with encryption keys outside PostgreSQL, its backups and the repository, supplied through deployment secret storage. Bind the protected material to job/code identity, user, purpose and expiry; keep a key identifier for rotation. Do not derive codes from verifier hashes or invent a cryptographic construction.
- Acceptance requires recording the concrete library/format, key provisioning, access controls, rotation and backup/key-retirement procedure after security review (ADR-024 does not already approve an email-encryption dependency). Deployment must retain required decryption keys only for the bounded live-job window; unavailable keys must fail closed, never send corrupt material or fall back to plaintext. Database encryption alone does not provide this separation. A backup containing ciphertext remains sensitive while its key exists.
- Retries deliver the original issued code and never create new codes, move expiry, reset attempts or alter issuance counters. Preserve ADR-031's uniform HTTP responses, dummy verification work, cooldown and hourly limit; do not count only successful sends. Add no endpoint or client contract change.

### Claiming, stale suppression and lifecycle

- Claim bounded batches using `FOR UPDATE SKIP LOCKED` and a persisted, expiring lease. Commit the claim before delivery; a crashed worker's lease becomes eligible again. Fence completion and rescheduling by lease ownership so a late worker cannot overwrite a newer claim. Bounded worker concurrency leaves excess jobs durable in PostgreSQL rather than dropping them on saturation.
- Immediately before every SMTP attempt, lock the user, then code, then job; revalidate lease ownership and eligibility. Suppress the job if the user is deleted/missing, verification is already complete for a verification job, the code is used/burned, expired, missing or superseded for the same user and purpose, or the recipient no longer matches the issuance identity. Bind recipient identity to the job through a protected value or identity version, without storing an extra plaintext address. Mark suppressed work terminal and erase its recoverable material. A reset for an already-verified user remains eligible.
- Serialize this final check and bounded SMTP submission against issuance/consumption using the same user-then-code locks as ADR-031. Hold those locks through the submission attempt, then record its outcome and commit. Lease claiming must not hold a job lock while acquiring user/code locks. Bound SMTP time below the lease duration and remaining code lifetime; do not start an attempt without that budget. This avoids knowingly submitting a superseded code, at the cost of delaying concurrent auth operations for that user.
- Once handed to SMTP, mail cannot be recalled. Provider delay, a timeout with ambiguous acceptance, or process loss can still result in old mail arriving after a newer code or after expiry. A lost database connection can release locks while the provider finishes; this boundary cannot be made atomic with PostgreSQL. Suppression guarantees eligibility at dispatch, not mailbox ordering or freshness at arrival. Verification still rejects stale codes under ADR-031.
- Track the worker and its child tasks in an owning `JoinSet`, observe failures, and participate in shared `CancellationToken` shutdown (BE-031). Stop admission, allow bounded in-flight completion, then cancel and await tasks. Unacknowledged jobs remain recoverable after lease expiry; shutdown cancellation must never mark them delivered.

### Retry, dead-letter and duplicate mail

- Treat successful SMTP acceptance as submitted, not proof of inbox delivery. Persist retry attempts and next-attempt time with bounded exponential backoff and jitter for transient failures. Cap attempts and total retry time at the original expiry; permanent failures, exhausted retries or protection failures enter a terminal dead-letter state. An expired/superseded job is suppressed rather than retried. Concrete timeout, lease, attempt and backoff bounds must be recorded before acceptance and tested against the 15-minute reset lifetime.
- Alert on dead-letter counts and monitor pending age, retries, lease recovery and suppression with bounded, content-free labels. Dead-letter records contain only minimal non-secret job metadata and a sanitized reason category; erase protected code material on terminal transition. Recovery requires a fresh user-requested issuance under existing limits, not replaying an expired or dead-letter credential. Provider outages must not cause automatic reissuance or bypass abuse limits.
- Delivery is at least once while eligible and within the retry budget, not exactly once or guaranteed inbox arrival. A crash after SMTP acceptance but before outcome commit can cause duplicate mail. Use a stable message identifier per job across retries, while recognizing SMTP does not promise deduplication. Duplicates carry the same code and expiry; never mint a replacement during retry. Document the possibility of duplicate and delayed mail for support.

### Retention and telemetry

- Keep ADR-034's `email_codes` retention unchanged: eligibility for deletion is `created_at < now - 24 hours`, with startup/hourly pruning in batches of at most 1,000. Do not delete code rows on send success, failure, expiry or consumption: they still support issuance-rate accounting.
- Erase recoverable job material immediately on submission or any other terminal state. On expiry, discard it on the next worker/cleanup pass, including for abandoned leases; dispatch must check expiry even if cleanup has not run. Cleanup runs at startup and hourly in bounded batches, so an outage can delay physical deletion but never authorize use after expiry. Purge remaining job metadata on the same 24-hour-from-code-creation schedule as ADR-034, including dead letters. Jobs must neither block code pruning nor leave orphaned material; remove dependent jobs first or use an equivalent atomic cascade. Do not copy ADR-007's seven-day published-row retention to email credentials.
- SEC-001 requires enforced redaction across logs, traces and metrics. Never emit codes, verifier hashes, encrypted payloads, keys, rendered email subjects/bodies, addresses or raw provider diagnostics. Routine metrics and cleanup logs use aggregate counts, bounded purpose/status and sanitized failure categories. If per-recipient failure correlation is needed, follow ADR-031's hashed-recipient requirement through the redaction layer; do not copy the current sender's user-ID logging into the cleanup path. Test errors, debug formatting and alerts too.

### Implementation scope and test plan (after acceptance)

The change must reach all three issuance callers and their shared `issue_code` transaction in `modules/auth/service.rs`; auth ports and PostgreSQL adapters; a forward-only migration and SQLx offline metadata; the email worker/adapter; bootstrap task ownership/shutdown; retention cleanup; deployment key instructions; and auth, retention, worker and telemetry fixtures/tests. Reuse the existing server/module boundaries and SMTP port. Existing HTTP, CLI, mobile, generated bridge and protocol fixtures require no behavior change.

Use injected `Clock` and `IdGenerator` (TST-003), `tokio::time::pause`/explicit advancement for timers, and channels/barriers for exact progress (TST-004). No wall-clock sleeps or real third-party SMTP calls. Use local controlled email adapters and real PostgreSQL integration/concurrency tests in `server/relay-server/tests/` (TST-009):

1. Cancel registration/resend/reset before commit, at commit completion and before any wake-up; assert atomic code/job rollback or persistence. Block/release SMTP to prove request cancellation cannot remove committed work. Retain a focused regression for the interim tracked registration sender.
2. Saturate delivery slots, cancel during graceful shutdown and forced shutdown, restart workers, and crash after claim; assert pending jobs survive and leases recover. Run competing workers and assert fencing and no lost jobs. Simulate SMTP acceptance followed by lost acknowledgement or outcome rollback; assert retry uses the same code/message identity and tolerates duplicates.
3. Advance time through retry deadlines, lease expiry, code expiry and retry exhaustion. Assert transient/permanent classification, bounded backoff, terminal dead-letter alerts, no late attempt and no unbounded retry loop. Fault key loading/decryption and database writes without exposing diagnostics.
4. Interleave resend, verify, reset-confirm, deletion and worker admission with barriers; assert lock ordering, no deadlocks and suppression of used, burned, expired, superseded or ineligible jobs. Check that verified users can still reset, both purposes remain independent, and duplicates cannot consume a code twice. Exercise the check-to-submit race and document the unavoidable in-flight SMTP boundary.
5. Preserve ADR-031's 60-second/five-per-hour accounting, latest-code rule, five-attempt burn and enumeration-safe responses, including when every delivery fails. At retention boundaries, assert active codes and the one-hour accounting window survive, payloads are erased, dead letters are purged and ADR-034's 24-hour/1,000-row cleanup remains correct after outages.
6. Capture logs/traces/metrics with synthetic secret sentinels on every success/failure/cleanup path; assert SEC-001 redaction and bounded labels, including subject codes, provider errors and protected material. Verify persisted job payloads contain no plaintext credentials and key rotation can drain eligible jobs without extending their lifetimes.

## Consequences

- **Positive:** Committing a code also commits its delivery intent. Request drops, process restarts and sender saturation no longer silently discard eligible work. Reuses PostgreSQL and `EmailSender`; preserves current client contracts, issuance limits and verification semantics. Stale suppression and bounded retention limit accidental delivery and credential exposure.
- **Negative:** Adds a migration, durable worker, leases, cleanup, key operations and security review. Recoverable material increases the impact of combined database-and-key compromise compared with hash-only storage. Bounded SMTP under auth locks increases per-user latency and contention. SMTP ambiguity permits duplicate/late mail, and provider outage or exhausted lifetime can still prevent delivery. This proposal does not repair the existing registration path by itself.

## Alternatives considered

- **Tracked sender only (interim):** Reuse it for registration now; no new ADR is required. It is small and conforms to task ownership, but in-memory tracking cannot close commit-to-spawn, saturation or crash gaps. It is not the durable recommendation.
- **Transactional email outbox with protected short-lived code material (recommended):** Preserves the exact issued code and atomic intent without reissuing or weakening limits. Accepts extra secret handling and at-least-once SMTP semantics; keep it separate from ADR-007's pointer-only message outbox.
- **Recompute/reissue on the worker:** A verifier hash is not a recoverable delivery payload. Generating a new random code at dispatch would require transactional reissuance, supersession and retry semantics, and could burn a code already delivered after an ambiguous SMTP result. Deterministic recomputation introduces a new secret-based credential design requiring separate review. Neither is a small reuse of ADR-031; not recommended.
- **External durable mail queue/provider job API:** Still needs atomic intent before handoff and protected credentials, plus another service/operational dependency. It does not remove the PostgreSQL-to-provider failure boundary; unnecessary for this scope.
- **Count only sent codes, longer client timeout or synchronous retry:** Sent-only accounting changes ADR-031 and ADR-034 assumptions and may weaken abuse controls; acceptance can be ambiguous. Timeouts/retries can reduce symptoms but cannot persist delivery intent and may duplicate mail. Not durability solutions.

## Revisit when

- Before acceptance: resolve the protection/key lifecycle and concrete retry/lease/SMTP bounds above; validate auth-lock contention with the bounded submission design.
- Mail delay regularly exceeds the code lifetime, duplicate delivery becomes unacceptable, or backlog/lock contention requires a different dispatch boundary or provider contract.
- ADR-031 code semantics or ADR-034 retention changes, a unified retention scheduler arrives, or key rotation/backup policy cannot meet the live-job protection window.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-007`, `DEC-010`, `DEC-011`)
- `docs/governance/04_backend.md` (`BE-031`, `BE-032`, `BE-035`, `BE-040`, `BE-041`, `BE-048`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-030`)
- `docs/governance/10_testing_quality.md` (`TST-003`, `TST-004`, `TST-005`, `TST-009`)
- [ADR-007](ADR-007-transactional-outbox.md), [ADR-024](ADR-024-auth-and-data-stack.md), [ADR-031](ADR-031-email-codes-resend-and-me.md), [ADR-034](ADR-034-email-code-retention.md)
