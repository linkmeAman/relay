# Relay: Project Plan

**Status:** Proposed
**Version:** 0.2
**Date:** 7 December 2026

## Changes from v0.1

- Timeline extended from 12 to 16 weeks, with explicit buffer and a cut list per phase.
- Highest-risk items (Flutter/Rust bridge, Tokio runtime lifecycle, push) are now spiked early, not in week 7+.
- Attachments and typing indicators moved out of the MVP into Phase 2.
- Multi-device behavior, receipts model, sync model, and E2EE posture are now explicit decisions (see doc 02).
- Security, retention, backup/recovery, and rate limiting are first-class MVP requirements, not afterthoughts.
- Added reliability SLOs, concurrency/failure test requirements, and an open-questions list.

## 1. Vision

Build a reliable, performance-conscious, real-time communication platform for Android and iOS, with a reusable Rust application core and a Rust backend. The initial product is a one-to-one messaging application with multi-device support per user. The architecture leaves room for group conversations, desktop clients, media, and voice/video without building them early.

The project is also a deliberate learning exercise in Rust, asynchronous systems, mobile engineering, distributed systems, and production operations. Learning goals are allowed to shape scope, but they must not silently compromise correctness goals.

## 2. Product scope

### MVP scope

- Account registration and authentication
- Device/session registration, listing, and revocation
- One-to-one conversations, multiple devices per user
- Real-time text messaging
- Persistent message history with cursor pagination
- Sent, delivered, and read states (semantics defined in doc 02, ADR-016)
- Coarse online/offline presence
- Offline message queue and synchronization
- Push notifications (generic content, no message text in payloads)
- Reconnection and missed-message recovery
- Account deletion and basic data retention enforcement
- Operational baseline: metrics, structured logs, backups with a tested restore

### Phase 2 (after MVP is stable, in this order)

1. Typing indicators (ephemeral, low risk, high polish value)
2. Attachments (object storage, upload/download, size and type limits, malware/abuse policy)
3. End-to-end encryption (see ADR-013; MVP is designed to be E2EE-ready, not E2EE)
4. Desktop client evaluation (Tauri 2)

### Explicitly deferred

- Voice and video calling
- Large public communities and server/channel features
- Bots and integrations
- Advanced moderation
- End-to-end encrypted group messaging
- Multi-region active-active deployment
- Microservices split

These are reconsidered only after the MVP has measurable usage and performance data.

## 3. Delivery principles

1. Build a vertical slice before broad feature development.
2. Retire the highest technical risks first with time-boxed spikes.
3. Start with a modular monolith, not microservices.
4. Persist messages before acknowledging server acceptance.
5. Assume networks retry, reorder, duplicate, and disconnect.
6. Use idempotency and deduplication rather than promising exactly-once network delivery.
7. Make decisions explicit (ADRs) before building on them; undecided "if included" items are not decisions.
8. Keep shared Rust crates independent of UI frameworks.
9. Measure performance before optimizing.
10. Treat mobile background execution as platform-managed; use APNs/FCM rather than permanent background WebSockets.
11. Do not implement cryptographic protocols from scratch.
12. Automate tests, formatting, linting, migrations, dependency audits, and builds early.

## 4. Roadmap

Indicative 16-week plan. It assumes roughly 15 to 20 focused hours per week; scale the calendar proportionally if actual hours differ. About 20 percent of each phase is buffer. Each phase lists what is cut first if it slips.

### Week 0: Decisions (2 to 3 days)

- Confirm ADR-013 to ADR-020 in doc 02 (E2EE posture, sequencing, sync, receipts, WebSocket auth, runtime ownership, retention, backup targets).
- Create repository skeleton with only the first crates (doc 04, section 5), CI for fmt, clippy, tests, and `cargo deny`/`cargo audit`.

**Exit criteria:** ADRs merged; CI green on an empty workspace.

### Weeks 1 to 2: Rust foundations

- Ownership, borrowing, lifetimes, structs, enums, traits, generics
- Error handling and testing
- Async Rust and Tokio fundamentals: tasks, channels, `select!`, cancellation, graceful shutdown
- Small async WebSocket echo server and client with heartbeat and reconnect

**Exit criteria:** Explain ownership and async task cancellation; echo server shuts down gracefully with no leaked tasks.
**Cut first:** advanced trait/generic exercises.

### Week 3: Risk spikes (time-boxed)

- **Bridge spike:** Flutter calls an async Rust function and receives a stream of events on a physical Android device and an iOS device or simulator. Prove: engine init is idempotent (Flutter hot restart), Tokio runtime ownership model chosen (ADR-018), pause/resume works, no panic crosses the FFI boundary.
- **Push spike:** register an FCM token and an APNs token with a throwaway server and deliver one notification to a real device.
- **Build spike:** Rust cross-compiles for Android and iOS in CI, including SQLCipher.

**Exit criteria:** Written spike notes; ADR-018 confirmed or revised. If a spike fails, re-plan before continuing.

### Weeks 4 to 5: Backend foundation

- Axum HTTP API and WebSocket endpoint
- PostgreSQL schema and server migrations (doc 03, section 4)
- Authentication, device sessions, refresh rotation with reuse detection
- WebSocket authentication and token refresh (ADR-017)
- Connection lifecycle, heartbeat, bounded outbound buffers, graceful drain on shutdown

**Exit criteria:** Two authenticated test clients exchange a message through the server.
**Cut first:** presence.

### Weeks 6 to 7: Reliability core

- Message idempotency and conflict rules
- Per-conversation sequence allocation (ADR-014)
- Per-user event log and cursor sync (ADR-015)
- Transactional outbox and publisher with `FOR UPDATE SKIP LOCKED` (ADR-007)
- Delivery and read semantics (ADR-016)
- Reconnect and history catch-up, `sync.reset_required` path
- Redis presence (coarse)

**Exit criteria:** Retries never duplicate messages; 100 concurrent sends to one conversation produce unique, gapless sequences; reconnecting clients recover missed events; killing the server mid-send loses nothing.

### Week 8: Server hardening and first baseline

- Rate limits and payload limits (doc 03, section 6)
- Session revocation kicks active connections
- Metrics, structured logs, readiness/liveness endpoints
- First 1,000-connection load test and written baseline

**Exit criteria:** Baseline numbers recorded for the documented environment.

### Weeks 9 to 11: Shared Rust client engine

- Domain and protocol crates, protocol golden-file tests
- SQLite with SQLCipher, local migrations (ADR-010)
- Pending-send queue, network manager, reconnect with jittered backoff
- Sync and reconciliation per doc 02, section 3.2
- Bridge API surface and generated code separation

**Exit criteria:** Engine passes a test harness simulating offline, duplicate, reordered, and gap scenarios; messages persist locally and synchronize.
**Cut first:** read receipts in the engine (keep delivered).

### Weeks 12 to 14: Mobile MVP

- Authentication, conversation list, chat screens, message states
- Push integration and notification handling
- Android and iOS lifecycle handling (foreground, background, resume)
- Device management screen (list and revoke)

**Exit criteria:** Two physical devices use the full messaging flow, including offline and reconnect.
**Cut first:** profile and settings polish.

### Weeks 15 to 16: Hardening and release readiness

- Soak test, failure injection (doc 02, section 6)
- Crash reporting, dashboards, alerts
- CI/CD and repeatable deployment
- Backup and restore drill against stated RPO/RTO
- Security review against the checklist in doc 03

**Exit criteria:** Documented performance baseline, known failure behavior, restore drill passed, repeatable deployment.

## 5. First vertical slice

Implement this before building a full chat interface:

1. Start the Axum server.
2. Connect two WebSocket clients with device sessions.
3. Authenticate both (access token on upgrade).
4. Client A sends a message with a stable client-generated idempotency key.
5. Server validates authorization.
6. In one transaction: allocate the conversation sequence, insert the message, append per-user events for each member, insert outbox rows.
7. Server acknowledges durable acceptance to A (`message.accepted`).
8. Outbox publisher wakes B's gateway; the gateway reads B's events after B's cursor and pushes them.
9. B acknowledges its cursor; the server records delivery and notifies A.
10. Disconnect B, send more messages, reconnect B; B recovers everything missed.

### Acceptance criteria

- Repeated submission with the same idempotency key and payload creates one stored message and returns the original acceptance.
- The same key with a different payload returns `idempotency_conflict`.
- 100 concurrent sends to one conversation yield unique, gapless, strictly increasing sequence numbers.
- A server crash after database commit does not lose the delivery event.
- A lost wake-up (Redis down) is repaired by the gateway safety poll or by reconnect sync.
- Offline recipients retrieve all missed messages in order.
- Acknowledgement semantics are explicit and tested.
- Ordering is defined per conversation (sequence) and catch-up is defined per user (event cursor).

## 6. Testing strategy

- **Unit:** domain rules, validation, idempotency logic.
- **Integration:** PostgreSQL transactions, outbox publisher, authentication, using real PostgreSQL (containers), not mocks.
- **Concurrency:** parallel sends to one conversation, parallel duplicate sends, parallel outbox publishers.
- **Protocol:** valid and invalid frames, version compatibility, golden fixtures checked into `docs/protocol/`.
- **Client:** local queue, retry, reconciliation, duplicate and out-of-order events, gap detection, local migration from every historical schema.
- **Property-based:** sync state machine (any sequence of drops, duplicates, reorders converges to server state).
- **End-to-end:** two users, multiple devices, offline and reconnect.
- **Load:** concurrent connections, throughput, slow consumers.
- **Failure injection:** database outage, Redis outage, process kill at each commit boundary, network partitions and latency (for example Toxiproxy), duplicate requests.
- **Security:** authorization tests per operation, token reuse and revocation, rate limit enforcement.

## 7. Performance objectives and SLOs

These are hypotheses to validate, not guarantees.

- Start with a 1,000 concurrent WebSocket load test.
- p95 server-side message accept under 100 ms, excluding network, in the documented test environment.
- p95 accepted-to-delivered-to-online-recipient under 300 ms on a single instance.
- p95 reconnect catch-up of 1,000 events under 2 seconds.
- Zero acknowledged messages lost across all failure injection scenarios.
- Track memory per connection, CPU, database pool saturation, queue depth, outbox lag, reconnect rate, and message latency.
- Expand to 10,000+ connections only after profiling and capacity testing.

## 8. Operational requirements (MVP)

- Backups: continuous WAL archiving plus periodic base backups; RPO 5 minutes, RTO 1 hour (ADR-020). Restore drill before release.
- Retention and deletion enforced by scheduled jobs (ADR-019).
- Rate limits at auth, connection, and message levels.
- Runbooks for: database failover/restore, outbox backlog, Redis outage, mass reconnect storm, token signing key rotation.
- Dependency auditing in CI (`cargo deny`, `cargo audit`).

## 9. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Rust learning curve delays product work | Learning exercises tied to project features; weeks 1 to 2 are explicit |
| Timeline optimism | 16 weeks, buffer per phase, cut list, scope moved to Phase 2 |
| FFI and runtime lifecycle complexity | Week 3 spike on real devices; narrow bridge API; ADR-018 |
| Mobile background restrictions | APNs/FCM wake-ups; sync on resume; no reliance on background sockets |
| Message loss during failures | Transactional outbox, durable per-user event log, failure injection tests |
| Duplicate retries | Idempotency keys, unique constraints, conflict semantics |
| Ordering anomalies under concurrency | Counter-row sequence allocation, concurrency tests |
| Sync correctness bugs | Single cursor model, property-based tests, reset path |
| Redis pub/sub loss | Wake-ups are hints only; safety poll and reconnect sync repair |
| Local schema migration failure | Forward-only migrations, tested from every version, rebuild-from-server fallback |
| Push credential and store review friction | Push spike in week 3; privacy disclosures prepared early |
| Premature microservices | Modular monolith until scaling evidence exists |
| E2EE retrofit pain | E2EE-ready schema and protocol now (ADR-013) |
| Unmeasured optimization | Repeatable benchmarks first |

## 10. Definition of MVP complete

The MVP is complete when two or more users can register, establish conversations, exchange persistent messages on multiple devices, see delivery/read states, receive notifications, use the app offline, revoke a device, delete their account, and recover state after reconnecting, with automated tests, a passed restore drill, and documented operational behavior.

## 11. Open questions (owner decisions needed)

1. Registration identity: handle plus password only, or email/phone verification? (Affects abuse controls and account recovery.)
2. What happens to a deleted user's sent messages in the other party's history: remove, or show as "deleted user"? (ADR-019)
3. Is a privacy-first positioning intended? If yes, pull E2EE forward before any public release.
4. Target hosting environment and budget for the benchmark baseline.
5. Weekly hours actually available (the timeline scales with this).
