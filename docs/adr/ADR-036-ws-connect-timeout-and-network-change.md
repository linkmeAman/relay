# ADR-036: Bound WebSocket Connection Attempts

- **Status:** Accepted
- **Date:** 2026-12-10
- **Deciders:** project owner, 2026-12-22 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

A pending message was observed to send after an app restart following a Wi-Fi interruption, but the phone evidence so far does not establish why. `WsClient::connect_with_timings` awaits TCP, TLS, and the WebSocket upgrade without a deadline. The 45-second `PRO-027` silence timer runs only after an upgrade succeeds; `PRO-029` then permits full-jitter retry delays up to 60 seconds. `PRO-030` specifies an immediate retry on app resume, not a default-network change. A local TCP listener that accepts but never answers the upgrade leaves `connect` pending in the behavior-documenting test. This demonstrates an unbounded upgrade wait, not that Android's cellular TCP connection was black-holed or that this caused the observed phone symptom.

The Android app has no discovered default-network callback and `apps/mobile/pubspec.lock` contains no connectivity plugin. The proposed platform channel uses Android's `ConnectivityManager.NetworkCallback` and adds no package; an alternative plugin would be a new dependency requiring separate review. Platform notifications are hints, not proof that the server is reachable.

Phone experiment evidence: the required resumed-activity availability check returned no matching activity during the initial polling; no timed runs were performed at that point. The prior report records one pending send that appeared after restart but no timed reconnect or server-upgrade evidence.

## Decision

Subject to owner acceptance, bound each complete TCP/TLS/WebSocket upgrade attempt to **15 seconds**, including DNS resolution where applicable. On expiry, cancel the attempt and treat it as a retryable transport failure. This is shorter than the 45-second established-connection silence threshold, while allowing more time than a typical LAN handshake on slow mobile links; it is a proposed starting point, not a measured optimum. Existing authentication and terminal protocol errors retain their treatment.

Android default-network callbacks and equivalent iOS behavior are deferred and require a separate Proposed ADR and owner acceptance before implementation. This decision authorizes only the 15-second connection deadline.

## Consequences

- **Positive:** A stalled connection attempt cannot remain pending indefinitely.
- **Negative:** Fifteen seconds can reject a viable slow handshake. Existing jittered reconnect backoff remains unchanged.

## Alternatives considered

- **Timeout plus Android network callback:** Deferred to a separate ADR; until then a newly restored network may still wait for the current attempt and backoff.
- **Network callback only:** Helps when a callback arrives, but cannot bound a stalled handshake when it does not.
- **Add `connectivity_plus`:** A new Dart dependency and its platform behavior would need review; the native Android callback and platform channel avoid adding it for this scope.
- **Rely on OS TCP timeouts or the 45-second heartbeat:** OS timing varies, and heartbeat monitoring begins after upgrade.

## Revisit when

Real-device and production measurements show unacceptable false timeouts or recovery latency, network-change recovery is designed, or the owner chooses a different reconnect policy.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-010`, `DEC-011`)
- `docs/governance/05_protocol.md` (`PRO-027`, `PRO-029`, `PRO-030`)
- `docs/governance/06_client_engine.md` (`CE-044`, `CE-045`)
- `docs/governance/09_security_privacy.md` (`SEC-001`)
- `docs/governance/10_testing_quality.md` (`TST-001`)
