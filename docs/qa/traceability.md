# Plan to device traceability

This maps the [MVP increments](../plans/mvp-increments.md) to source and test locations. Paths are repository-relative. Test paths identify available tests, not a claim that CI passed. [Device run](device-run-2026-12-16.md) rows describe a CLI run at an older commit; every phone step was blocked. An owner exit check is not implied by source or test presence. A dash means no implementation is claimed for that layer in the row.

## Increment 1 — terminal accounts and chat

| Plan item | ADR / rule IDs | Backend code | Client core / bridge | Mobile | Tests | Evidence |
|---|---|---|---|---|---|---|
| Signup and verification | ADR-025, ADR-031, REL-014 | `server/relay-server/src/transport/http/auth_routes.rs` | `crates/relay-core/src/account/mod.rs`, `crates/relay-bridge/src/api/account.rs` | `apps/mobile/lib/features/auth/presentation/screens/sign_up_screen.dart` | `server/relay-server/tests/auth_codes_pg.rs` | Device run row 1, CLI |
| Sign-in and session | ADR-017, ADR-031, REL-015 | `server/relay-server/src/modules/auth/service.rs` | `crates/relay-core/src/account/session.rs`, `crates/relay-bridge/src/api/account.rs` | `apps/mobile/lib/features/auth/presentation/screens/sign_in_screen.dart` | `crates/relay-core/tests/accounts.rs` | Device run row 2, CLI |
| Open chat and history | ADR-027, REL-016 | `server/relay-server/src/transport/http/conversation_routes.rs` | `crates/relay-core/src/chat/mod.rs`, `crates/relay-bridge/src/api/chat.rs` | `apps/mobile/lib/features/chat/presentation/screens/new_chat_screen.dart` | `server/relay-server/tests/conversations_http_pg.rs` | Device run rows 3, 7, CLI |
| Send and live receive | ADR-007, ADR-014, REL-018, REL-019 | `server/relay-server/src/modules/messaging/service.rs`, `server/relay-server/src/transport/ws/handler.rs` | `crates/relay-core/src/chat/sync_driver.rs`, `crates/relay-bridge/src/api/chat.rs` | `apps/mobile/lib/features/chat/presentation/screens/conversation_screen.dart` | `server/relay-server/tests/ws_chat_pg.rs`, `server/relay-server/tests/send_pg.rs` | Device run 4a FAIL (F1; the CLI now refuses a concurrent same-login send), 4b PASS with a second device profile |
| Offline catch-up and reconnect | ADR-015, ADR-029, REL-021 | `server/relay-server/src/modules/sync/service.rs` | `crates/relay-core/src/chat/sync_driver.rs` | `apps/mobile/lib/features/chat/data/bridge_chat_repository.dart` | `crates/relay-core/tests/sync_driver.rs` | Device run rows 5–6, CLI |
| Sign-out and revoke | ADR-017, SEC-011 | `server/relay-server/src/transport/http/device_routes.rs` | `crates/relay-core/src/account/mod.rs`, `crates/relay-bridge/src/api/account.rs` | `apps/mobile/lib/features/profile/presentation/screens/you_screen.dart` | `server/relay-server/tests/session_revocation_control_pg.rs` | Device run rows 8–9, CLI |

## Increment 2 — Flutter app

| Plan item | ADR / rule IDs | Backend code | Client core / bridge | Mobile | Tests | Evidence |
|---|---|---|---|---|---|---|
| Signup, sign-in, sign-out | ADR-031, REL-030 | `server/relay-server/src/transport/http/auth_routes.rs` | `crates/relay-bridge/src/api/account.rs` | `apps/mobile/lib/features/auth/data/bridge_auth_repository.dart` | `apps/mobile/test/features/auth/application/session_controller_test.dart` | Phone P2–P8 not run |
| Open chat, send, receive, history | ADR-027, REL-031 | `server/relay-server/src/transport/http/conversation_routes.rs`, `server/relay-server/src/transport/ws/handler.rs` | `crates/relay-core/src/chat/mod.rs`, `crates/relay-bridge/src/api/chat.rs` | `apps/mobile/lib/features/chat/data/bridge_chat_repository.dart` | `apps/mobile/test/features/chat/presentation/conversation_screen_test.dart` | Phone P2–P8 not run |
| Offline queue, restart and sync | ADR-010, ADR-015, REL-029 | `server/relay-server/src/modules/sync/service.rs` | `crates/relay-core/src/chat/store.rs`, `crates/relay-core/src/chat/sync_driver.rs` | `apps/mobile/lib/features/chat/application/conversation_controller.dart` | `crates/relay-core/tests/chat_runtime.rs` | Phone P2–P8 not run |
| Bridge and lifecycle | ADR-018, REL-010, REL-013 | — | `crates/relay-bridge/src/api/engine.rs`, `crates/relay-core/src/runtime.rs` | `apps/mobile/lib/services/engine/engine_service.dart` | `crates/relay-core/tests/runtime_lifecycle.rs` | Owner spike evidence not proven |

## Increment 3 — multi-device polish

| Plan item | ADR / rule IDs | Backend code | Client core / bridge | Mobile | Tests | Evidence |
|---|---|---|---|---|---|---|
| Devices and revocation | ADR-017, REL-032 | `server/relay-server/src/modules/devices/service.rs` | `crates/relay-bridge/src/api/account.rs` | `apps/mobile/lib/features/devices/presentation/screens/devices_screen.dart` | `apps/mobile/test/features/devices/presentation/devices_screen_test.dart` | Device run row 9, CLI; phone not proven |
| Multi-device history and close-code UX | ADR-015, REL-030 | `server/relay-server/src/transport/ws/registry.rs` | `crates/relay-core/src/chat/sync_driver.rs` | `apps/mobile/lib/features/chat/presentation/widgets/chat_connection_banner.dart` | `crates/relay-core/tests/sync_driver.rs` | Multi-device phone convergence not proven; core and CLI sign out on every `4002` (CE-043, PRO-020); the CLI guards F1 with a connection lock; server `4002` on replacement conflicts with PRO-019 until ADR-040 (Proposed) is decided |
| Account deletion and tombstone | ADR-022, REL-041 | Not implemented | Not implemented | Not implemented | — | Not proven; Increment 3 |

## Increment 4 — read receipts

| Plan item | ADR / rule IDs | Backend code | Client core / bridge | Mobile | Tests | Evidence |
|---|---|---|---|---|---|---|
| Explicit delivery and read cursors | ADR-016, REL-021, REL-031 | Not implemented | Not implemented | Not implemented | — | Not proven; Increment 4 |

## Increment 5 — push notifications

| Plan item | ADR / rule IDs | Backend code | Client core / bridge | Mobile | Tests | Evidence |
|---|---|---|---|---|---|---|
| Push wake-up, registration and resume sync | ADR-011, BE-011, SEC-029 | `server/relay-server/src/infrastructure/outbox/publisher.rs` (no-op publisher; delivery not implemented) | Not implemented | Not implemented | — | Not proven; Increment 5 |

## Known gaps and deferrals

- Receipts: explicit delivery and read cursors wait for Increment 4, ADR-016.
- Push: APNs/FCM delivery and registration wait for Increment 5, ADR-011. `NoopPushPublisher` reports success and causes push rows to be marked published without delivery; address this when starting Increment 5.
- Multi-instance wake and revocation fanout: wait for G4 hosting and Redis wiring, REL-020 and REL-024; current delivery is single-instance.
- Account deletion and park/restore application: wait for Increment 3 and ADR-022.
- Rate limits: wait for hardening before G4 public exposure, SEC-018–SEC-022.
- Metrics exporter: ADR-028 is Proposed and awaits owner acceptance; G4 REL-025.
- User-event and session retention jobs: wait for G7 and ADR-022.
- Flutter `integration_test` journey: waits for G6, UIA-041.
- G1 spike and runtime evidence: owner evidence is pending, DEC-018 and DEC-019; physical-device exit checks remain unproven.
- Android backup policy and the material UI dependency need owner decisions. Connect timeout awaits Proposed ADR-036.

## Owner decisions pending

- [ADR-028 — server metrics exporter](../adr/ADR-028-server-metrics-exporter.md): Proposed.
- [ADR-035 — CI speed](../adr/ADR-035-ci-speed.md): Proposed.
- [ADR-036 — WebSocket connect timeout and network change](../adr/ADR-036-ws-connect-timeout-and-network-change.md): Proposed.
- [ADR-040 — replaced connection close code](../adr/ADR-040-replaced-connection-close-code.md): Proposed; owner acceptance is pending. The server's `4002` on replacement conflicts with PRO-019 until then; the withdrawn `GET /v1/me` verification is parked as option C.
