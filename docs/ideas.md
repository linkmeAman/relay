# Ideas for Relay

These are ideas, not decisions. None of the proposed changes here is built. An idea that affects architecture needs an accepted architecture decision record (ADR) first (DEC-001); only the owner can accept one. Existing pieces mentioned below may already be built.

Sizes are rough estimates of effort, not schedules. The suggested order is a proposal, not a release plan.

## Product

### 1. Update notice in the app

**What you would notice:** The app could say that a newer version is available and offer a link to it. Apps installed directly, outside an app store, do not update themselves.

**How it would work:**
1. The mobile app compares its existing Settings version with a chosen release listing on GitHub.
2. If a newer suitable release exists, it shows a notice and opens the release page. You still download and install it yourself, following [the release guide](release.md).

**What it needs:** An accepted ADR for the release lookup and trust policy; mobile app and release process changes. Size: medium.

**Risk or limit:** GitHub releases are currently pre-releases ([ADR-038](adr/ADR-038-public-repository-and-release-distribution.md)); the check must handle those deliberately. An unavailable listing must not block the app. Check the signer through a separate trusted channel before installing.

### 2. Default server in released apps

**What you would notice:** A fresh release would have a server address filled in. You could still change it before you sign in.

**How it would work:**
1. The Android release workflow supplies the existing build setting for the default address.
2. The mobile app already uses such a default when no saved address exists. It does not check it like a typed address, so the release build must check it first.

**What it needs:** A new accepted ADR: [ADR-038](adr/ADR-038-public-repository-and-release-distribution.md) deliberately leaves the release default empty. The owner must choose an appropriate server and access policy; release configuration and tests change. Size: small once decided.

**Risk or limit:** A public app would reveal the address. A new default must never move an existing session to another server; the app already refuses that today and must keep doing so.

### 3. Hidden diagnostics page

**What you would notice:** A deliberate action in Settings could open a page with the app version, connection state and latest safe error category.

**How it would work:**
1. The page shows the version built into the app and the connection state that the chat banner already gets from the client engine.
2. The app records or receives a short, approved error category and shows it without raw error text.

**What it needs:** Mobile UI and tests, and possibly the Rust core and bridge for a safe last error. An ADR is needed if the bridge or diagnostic architecture changes; otherwise no new ADR is expected. Size: medium.

**Risk or limit:** No message content, credentials, addresses, identifiers or other personal data should appear. Hiding a page is not a privacy control; test the allowed values against SEC-001.

### 4. Fetch missed messages in groups

**What you would notice:** Catching up after time offline could take fewer requests and feel faster when several messages are waiting.

**How it would work:**
1. The sync driver in `crates/relay-core/src/chat/sync_driver.rs` currently calls `fetch_message`, which asks for a one-message history page for an event or send confirmation.
2. It could group suitable missing messages by conversation, request history pages, match each message to its event, then save and advance safely in order. Server events still carry pointers, not message bodies (PRO-012).

**What it needs:** No new ADR while it uses the existing history request; a new request or message bodies inside events would need one. Client core and tests change. Size: medium.

**Risk or limit:** Gaps, retries, parked messages, duplicate events and interrupted saves must not skip or duplicate messages. Benefit depends on the backlog and measurement.

### 5. React to a phone network change

**What you would notice:** Switching networks could prompt a quicker reconnect, without restarting the app.

**How it would work:**
1. The phone platform reports a network change to the Flutter app through a platform channel, a way for Flutter and native phone code to communicate.
2. The app informs the Rust client engine, which safely cancels or retries its connection and resumes sync under the agreed retry policy.

**What it needs:** A separate accepted ADR, explicitly deferred by [ADR-036](adr/ADR-036-ws-connect-timeout-and-network-change.md); Android and iOS platform work, mobile app, bridge, core and tests. Size: large.

**Risk or limit:** A network notification does not prove the server is reachable. Repeated changes must not cause reconnect storms, and background behavior differs by phone.

## Technology

### 6. One automatic Android journey

**What you would notice:** A repeatable test on an Android emulator, a simulated phone, would show whether a basic journey still works.

**How it would work:**
1. Start an isolated test server and email capture service; the test creates and verifies a new account in the app.
2. Send a message to a prepared second user, stop the app process, reopen it and check the message remains visible.
3. Run the journey in the mobile test workflow and report a clear pass or failure.

**What it needs:** Test setup, mobile automation and workflow changes. No ADR is expected if existing boundaries and tools suffice; a new framework needs an accepted ADR if it affects the architecture (DEC-001). Size: large.

**Risk or limit:** A simulated phone cannot replace real-device checks. Email verification, process termination and startup timing can make the test flaky unless carefully controlled.

### 7. Terminal client mode using the shared core

**What you would notice:** A second mode of the command-line client could exercise the same offline and sync engine as the mobile app.

**How it would work:**
1. The existing `apps/cli` selects the new mode while retaining its present commands.
2. That mode starts `relay-core`, uses its account and chat services, and presents their results in the terminal.

**What it needs:** A new accepted ADR superseding the relevant restriction in [ADR-025](adr/ADR-025-mvp-increments-and-cli-client.md), which forbids the CLI from depending on `relay-core`; CLI, dependencies, architecture checks and tests change. Size: large.

**Risk or limit:** Desktop storage and credential handling need an explicit safe design; the existing development-only session file is not a production credential store.

### 8. Split the large sync function

**What you would notice:** No intended change to messaging. The sync code would be easier to review and fix.

**How it would work:**
1. In `crates/relay-core/src/chat/sync_driver.rs`, extract cohesive pieces of `connected_inner` into small functions within the existing driver.
2. Keep ordering, cancellation, error handling and storage behavior intact; run the existing sync tests and add a focused check only where needed.

**What it needs:** Client core and tests. No ADR is expected for a behavior-preserving internal refactor. Size: medium.

**Risk or limit:** A mechanical split can still change timing or lose an error path; review and regression tests matter.

### 9. Separate notification worker

**What you would notice:** A slow notification provider would be less likely to delay the server's live message wake-ups. Notifications would still be hints; the app gets messages by syncing.

**How it would work:**
1. The server saves messages and notification work together in its outbox, a durable queue stored in the database.
2. Separate workers claim wake-up and push work independently, preserving retries, recovery and monitoring.

**What it needs:** An accepted ADR for worker isolation and claim ownership; server outbox, startup, operations and tests change. [ADR-011](adr/ADR-011-push-notifications-for-background-delivery.md) requires content-free push. Size: large.

**Risk or limit:** The current server starts a no-op push publisher, not a live provider. The existing publisher processes both topics in one batch, so isolation must avoid workers claiming each other's jobs and retain crash recovery.

### 10. Refuse unsafe server startup

**What you would notice:** The server would stop with a clear operational error if its database is too old or another server instance already holds the right to run.

**How it would work:**
1. Server startup checks the database against its embedded migrations, the ordered database changes; migrations remain a separate command.
2. It obtains and holds a database-backed exclusive lease before accepting traffic, and stops safely if it cannot hold it.

**What it needs:** An accepted ADR for version compatibility and single-instance policy; server startup, deployment guidance and tests change. Size: medium.

**Risk or limit:** A strict version check can prevent planned upgrades or rollback; define compatibility first. Lease loss, shutdown and recovery must be tested. A single-instance rule also blocks future scaling.

### 11. Short load test before server sizing

**What you would notice:** The owner gets evidence about responsiveness and resource use before choosing a server size.

**How it would work:**
1. Use an isolated test environment and synthetic users to exercise connections, sending and catching up.
2. Record the workload, environment, response times, errors and resource use; repeat on candidate sizes and choose with headroom.

**What it needs:** A test scenario, environment and a short results note; no ADR is expected for a test using existing infrastructure. Size: medium. This complements, rather than replaces, the required gate capacity evidence.

**Risk or limit:** A short synthetic run cannot predict every traffic spike or long-running failure. Do not use real customer data.

## Way of working

### 12. One status page

**What you would notice:** One short `docs/STATUS.md` would show current work, blockers, next steps and links to evidence.

**How it would work:**
1. Summarize the current position from existing plans and gate records.
2. Update the page when work changes, linking to the detailed records instead of copying them.

**What it needs:** A new status page and a maintenance habit; no ADR is expected if required gate evidence and decision records remain intact. Size: small.

**Risk or limit:** It can go stale or contradict detailed records; name an owner and keep the evidence authoritative. The repository is public, so no private details or open security problems belong on it.

### 13. Backlog as GitHub issues

**What you would notice:** Each piece of work would have a visible issue, and its linked pull request could close it when merged.

**How it would work:**
1. Write a small issue with the outcome and acceptance checks; link any relevant decision or gate evidence.
2. Link the pull request with a closing reference and check that the issue closes when the change merges.

**What it needs:** Owner agreement on the habit and migration of active backlog items; no ADR is expected. Size: small.

**Risk or limit:** Public issues must not contain private details. Closing an issue does not replace review, gate evidence or an accepted ADR.

### 14. Two active items and a two-week release rhythm

**What you would notice:** A shorter visible list of active work and a regular chance to receive a small release.

**How it would work:**
1. The owner selects at most two active items and finishes or pauses one before starting another.
2. Every two weeks, review what is ready and release only if the existing checks, applicable gates and owner sign-off pass.

**What it needs:** Owner agreement and a visible status or backlog; no ADR is expected if gate rules remain unchanged. Size: small.

**Risk or limit:** The cadence is a target, not permission to ship unfinished or unsafe work; interruptions may make a release impossible.

Verification limit: These descriptions are based on repository code and documents, not a running app, server, emulator, provider or live GitHub configuration. Future effort and performance are unmeasured.

| Idea | Size estimate | Needs a decision? | Suggested order and reason |
|---|---|---|---|
| 12. Status page | Small | Owner agreement; no ADR expected | 1 — make current work visible |
| 13. GitHub backlog | Small | Owner agreement; no ADR expected | 2 — track the work |
| 14. Focus and release rhythm | Small | Owner agreement; no ADR expected | 3 — use the visible backlog |
| 11. Load test | Medium | No ADR expected | 4 — inform hosting choice |
| 10. Safe startup | Medium | Accepted ADR | 5 — protect deployment |
| 6. Android journey | Large | ADR only if a new tool affects the architecture | 6 — catch journey regressions |
| 8. Split sync function | Medium | No ADR expected | 7 — ease sync changes |
| 5. Network change | Large | Accepted ADR | 8 — improve reconnect experience |
| 3. Diagnostics | Medium | ADR if architecture changes | 9 — help investigate failures |
| 1. Update notice | Medium | Accepted ADR | 10 — make releases discoverable |
| 2. Default server | Small | Accepted ADR | 11 — after hosting and access decisions |
| 4. Grouped fetch | Medium | No ADR with the existing history request | 12 — after measuring catch-up |
| 9. Notification worker | Large | Accepted ADR | 13 — before real provider delivery |
| 7. Core-backed CLI mode | Large | Superseding accepted ADR | 14 — after core behavior stabilizes |
