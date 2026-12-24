# Relay next-steps plan after PR #27 (2026-12-22)

> **Historical plan:** Written on 2026-12-22 and kept for reference. It is not the current plan; later work and accepted ADRs supersede parts of it.

**Status:** Owner approved starting Phase 0. Later implementation remains subject to Accepted ADRs and gate evidence; this plan does not accept decisions or sign gates. Baseline: `2c116c6`.

## Ground rules

- **One increment at a time.**
  - At most 2–3 lanes run in parallel.
  - Every PR is reviewed and squash-merged (WF-003) before the next starts.
  - Commits use conventional format and cite rule IDs.
- **"Needs ADR-0xx" means that ADR is Accepted by the owner.**
  - Drafts stay Proposed, and no code builds on them (DEC-001, DEC-004).
  - A pending decision never blocks unrelated work.
- **ADR numbers:**
  - This drafting batch creates **ADR-041 through ADR-045** in order (DEC-010: sequential, no gaps, no reuse).
  - Each number is assigned when its file is created; subsequent drafts continue at ADR-046.
- **Gates:**
  - Evidence inventories start now; nothing is pre-signed.
  - Gates are signed **in order**: G1 before G2 before G3 (REL-004).
  - No interpretation note may act as a waiver (DEC-015).
- **Phone runs:**
  - One Android phone plus the CLI is **partial, exploratory evidence**. The release procedure needs two phones (`docs/qa/phone-test.md:3`).
  - The phone is an owner device: the integration lead coordinates and the owner runs or approves each run.
- Changes touching the same file area (for example the `sync_driver.rs` reconnect loop) run sequentially on one lane.

## Phase 0: Baseline and unblock (no product code or Accepted ADR needed; Phase 0 start approved)

- **0a, CI:**
  - In `audit.yml`, replace `rustsec/audit-check` with a pinned `cargo install cargo-audit --locked && cargo audit`.
  - Set the job to `permissions: contents: read`. This drops `checks: write` and does not add `issues: write` (WF-020, SEC-041).
  - Fix the cargo-deny toolchain with the `rust-version: 1.100.1` input, or by running cargo-deny on the runner.
  - No `taiki-e/install-action`, because ADR-035 is only Proposed. No suppressing advisories to get green.
  - **Exit:** a manual `workflow_dispatch` of Audit is green, and Governance is green once the owner adds the secret.
- **0b:** cherry-pick `281d89a`, which declares `fake_async` as a dev dependency (`flutter test` in the Linux container).
- **0c:** inventory stale merged branches and worktrees. **Delete only with owner OK.** Keep the parked ADR-040 verification branch as evidence.
- **0d, phone baseline on HEAD (owner device; partial evidence):**
  - Run one Android phone plus the CLI through `docs/qa/phone-test.md` P0–P9.
  - Record the APK commit and the server commit separately in `docs/qa/device-run-2026-12-2x.md`.
- **0e, drafts (one PR, all Proposed):**
  - **[ADR-041](../adr/ADR-041-push-token-registration-and-fcm-auth.md):** push token endpoint (`PUT /v1/devices/current/push-token`) and FCM HTTP v1 auth.
  - **[ADR-042](../adr/ADR-042-websocket-auth-failure-bound.md):** terminal bound for repeated WS auth failures.
  - **[ADR-043](../adr/ADR-043-storage-recovery-policy.md):** storage-recovery policy, including how the "recovery blocked" diagnostic reaches the UI.
  - **[ADR-044](../adr/ADR-044-readiness-probe-deadline.md):** readiness whole-probe deadline.
  - **[ADR-045](../adr/ADR-045-proxy-client-identity-and-abuse-escalation.md):** client IP identity behind the tunnel (trusted proxy and forwarded headers).
  - **[ADR-047](../adr/ADR-047-login-failure-delay-schedule.md):** SEC-018 login delay schedule.
  - **[ADR-048](../adr/ADR-048-frame-abuse-escalation-to-4009.md):** PRO-025 4009 escalation threshold.
  - **[ADR-049](../adr/ADR-049-redis-for-ephemeral-state-with-interim-in-process-rate-limit-counters.md):** Redis and interim in-process counters.
  - Also `docs/gates/G1.md` and `G2.md` as **unsigned** evidence inventories.
- **0f:** this plan lands in `docs/plans/`.

## Phase 1: Abuse protection (rules SEC-018–022 already fix the values; no new ADR)

- **Authority for in-process limiting:**
  - `governor` / `tower_governor` are named in `prj-docs/03_technology_stack.md:55` for in-process limiting, with Redis counters for cross-instance limits.
  - DEC-007 does not require an ADR for this dependency class.
  - The PR still needs WF-018 vetting, a WF-017 workspace declaration, a `deny.toml` wrapper entry like `redis` (line 82), and a cargo-audit run.
  - Accepted ADR-049 permits interim in-process counters and requires shared counters in Redis before a second server serves traffic.
- **1a, smallest usable increment:**
  - SEC-020 per-user send bucket and SEC-022 per-connection frame bucket, replying `rate_limited` with `retry_after_ms`.
  - No client change: `relay-sync/src/lib.rs:291` already backs off and keeps pending sends.
  - The 4009 escalation waits for ADR-048.
  - Tests: one shared limit across a user's devices, refill, independent users, frame abuse.
  - **Exit:** normal Android↔CLI chat is unaffected; a CLI flood is throttled and then recovers.
- **1b, HTTP limits exactly as the rules say:**
  - SEC-018: login, `(handle, IP)`. SEC-019: registration, per IP. SEC-021: WS connections, per IP.
  - Use the socket peer IP from Axum `ConnectInfo`.
  - Behind the tunnel every peer is the loopback address, so the limits act per handle and globally. That is strict, but it follows the rules as written.
  - Forwarded headers are trusted **only after ADR-045**.
  - The "increasing delay" is added after ADR-047.
  - Resend and reset limits are **not changed**; ADR-031 already sets them (`modules/auth/service.rs:38`).
  - Limiter maps are bounded and have eviction.
- **Owner rule:** no remote-friend tunnel sessions until 1b merges.
- **Before G4:** correct per-client IP limiting behind the tunnel (after ADR-045) plus tests. Merging 1b alone is not G4 evidence for SEC-018/019/021.

## Phase 2: Session lifecycle (sequential PRs on one client lane plus a server lane)

- **2a, needs ADR-040 (option A, close code 4012):**
  - Server: separate the replace and revoke signals so that revoke wins a race.
  - Client: map 4012 to Replaced and keep the credentials.
  - Update fixtures and the close-code docs.
  - Ship as one `compat` PR, and update the `ws/mod.rs:327` test with an ADR citation.
- **2b, needs ADR-042:** stop after N consecutive Unauthorized responses that follow a successful refresh; keep the credentials; show "Can't connect – Retry".
- **2c, needs ADR-036 (the 15 s connect timeout part only).**
- **2d:** core cold-offline restore (F2; ADR-010 is Accepted). The recovery diagnostic waits for ADR-043.
- **2e, needs ADR-044:** readiness whole-probe deadline. `transport/http/mod.rs:57-82` has no timeout today.
- **Exit:**
  - A CLI replacement prints "replaced" and the credentials are kept.
  - Revoking still signs the device out with 4002.
  - Airplane-mode flapping on the phone keeps the session.
  - A short phone re-run passes.

## Phase 3: Cross-instance revocation (G2 rules SEC-011 and OPS-016; needs ADR-028)

- Implement Accepted ADR-055: workspace `redis = "=1.8.5"`, defaults disabled, `tokio-comp` only, sole consumer `relay-server`, existing `deny.toml` wrapper and application lockfile; only a crate-scoped `xxhash-rust` / `BSL-1.0` licence exception. Pin integration tests and Compose to ADR-055's exact image digest. No code uses Redis yet; the first PR must provide size, ordered handling during pending commands, cancellation/shutdown, dependency/platform/advisory review and passing deny/audit evidence. Decide and enable TLS before deployment.
- Redis SessionKicker publishes and subscribes on `user:{id}` (ADR-017).
- Add a degraded gauge, plus a **real alert rule** committed under `infrastructure/monitoring/`.
- Rate-limit counters move to Redis under Accepted ADR-049 before a second server instance serves traffic.
- Required tests (outstanding): revoke across two instances; exercise ADR-054 recovery/timeout/subscription/epoch bounds and the SEC-012 PostgreSQL check 3 s before expiry with a 1 s pool-inclusive timeout and fail-closed stop, leaving ADR-052's 2 s socket deadline. See the [Redis outage runbook](../runbooks/redis-outage.md).
- WakeBus and presence are not in scope (ADR-009 trigger).

## Phase 4: Increment 4, receipts (G3 REL-021; ADR-016 and PRO-040 as specified, no new ADR)

- Persist **validated** `sync.ack`: reject future and unauthorized cursors.
- Delivered is emitted once per message, when the first device ack covers it. Compare against the previous maximum `acked_event_seq` across **all** of the user's devices, including revoked ones.
- Add a Postgres test for concurrent acks from two devices.
- `conversation.read` and propagation of the read cursor.
- Local receipt cursors (SQLCipher migration and fixture), tick UI, and a CLI status column.
- **Exit:** offline peer shows Sent; peer comes online, Delivered; peer reads, Read; a second device converges.

## Phase 5: Increment 5, push on Android FCM first (needs ADR-041 and a Firebase project)

- Stop the no-op publisher from marking rows published (E6).
- FCM adapter with a content-free payload (SEC-029).
- Push tokens are registered, rotated, and cleared on revoke.
- A push tap triggers `resume()` sync; no background socket (CE-047).
- An **early FCM spike** can run sooner, so that G1 is blocked only on the Apple side.
- APNs once the Apple account and device exist.

## G1 track (required before any G2 sign-off; REL-010–013, REL-004)

- iOS native linking plus a simulator bridge job on a macOS CI runner (REL-010 allows a simulator).
- FCM **and** APNs token spikes with delivery to a real device (REL-011).
- Cross-compiled SQLCipher builds green in CI (REL-012).
- ADR-018 confirmation (REL-013).
- Owner provides the Apple account, an iOS device and a Firebase project **early**.

## Phase 6: Product debt

- Account deletion and parked tombstones (ADR-022; REL-032 and REL-041).
- Multi-generation storage recovery plus its diagnostic (needs ADR-043).
- Flutter `integration_test` (F15).
- History-cache fallback diagnostic.
- Retention jobs (E12).
- Two-phone run.

## Phase 7: G4–G7 hardening

- Full metrics; k6 baseline of 1,000 connections; soak and failure injection.
- Backup and restore drill; runbooks; SLOs.
- Hosting decision (Q4); Redis WakeBus when a second instance is real.
- Gate records G3–G7, each signed in order.

## Owner decisions (ranked; recommendations remain subject to owner acceptance)
1. **Add `BRANCH_PROTECTION_TOKEN`:** a fine-grained token, repository-scoped, with Administration read-only.
2. **Accept ADR-040 option A (4012).**
3. **Start provisioning the Apple account, an iOS device and a Firebase project now.** G1 needs them, and G2 cannot be signed before G1.
4. **Accept ADR-028 (metrics).** Phase 3 needs it. Follow up by correcting WF-015’s `relay-observability` routing requirement for the server-local instrumentation before the next gate (DEC-013).
5. **Accept ADR-036** (narrowed to the 15 s connect timeout); Android network callbacks require a separate Proposed ADR and owner acceptance before implementation.
6. **Rule:** no remote-friend tunnel sessions until Phase 1b merges.
7. **OK to delete the stale branches and the worktree (0c).**
8. **Review the 0e drafts as they arrive.** Recommendations:
   - **Auth bound:** 3 consecutive failures; reset on caught-up, resume or manual retry; never clear credentials.
   - **Readiness deadline:** 2 s.
   - **Storage recovery:** never auto-delete; keep at most 3 generations; salvage pending sends, de-duplicated by `client_message_id`.
   - **Proxy identity:** trust `CF-Connecting-IP` only from the local cloudflared.
9. **ADR-035 (CI speed):** low priority; accept nextest only, or defer.
