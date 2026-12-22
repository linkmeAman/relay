# ADR-041: Current-device push registration and FCM server authentication

- **Status:** Proposed
- **Date:** 2026-12-22
- **Deciders:** project owner

## Context

[ADR-011](ADR-011-push-notifications-for-background-delivery.md) is the Accepted parent: APNs/FCM, generic alerts with a conversation identifier, sync after every hint, and removal of provider-invalid tokens are already decided. This proposal fills the device-registration and server-authentication gap, with Android FCM first and APNs later.

At baseline `2c116c6`, `server/relay-server/migrations/0001_identity.sql:16` already owns nullable `devices.push_provider` and `push_token`. Device registration and revocation live in `server/relay-server/src/modules/devices/service.rs:56` and `:107`; HTTP device handlers are in `server/relay-server/src/transport/http/device_routes.rs:15`. No push-token endpoint is registered in `transport/http/mod.rs:87`. `server/relay-server/src/infrastructure/outbox/publisher.rs:79` returns success from its no-op adapter, and `:116` marks successful rows published. That is not delivery evidence.

The [plan](../plans/next-steps-2026-12-22.md#owner-decisions-ranked-recommendations-remain-subject-to-owner-acceptance) recommends an FCM-first integration; it does not prescribe a signing crate or endpoint validation limits.

## Decision

Recommend the following option, subject to owner acceptance; no endpoint or dependency is introduced by this draft.

1. Add authenticated, idempotent `PUT /v1/devices/current/push-token`. Proposed JSON fields are `provider` and `token`: initially only `provider: "fcm"` with a nonempty opaque token is accepted. An explicit pair of nulls clears registration; missing fields, mixed nulls, unsupported providers and empty tokens are invalid requests. Recommend a 4 KiB UTF-8 token limit and 8 KiB request-body limit as new owner choices (alternative: provider-documented limits). These are not inherited from the message-body rule.
2. Resolve user and current device from the authenticated caller, never a client-supplied device ID. Update only an active owned device through the devices service/repository, serialized with revoke so registration cannot resurrect a revoked device. Replace the previous token on rotation. Return `204` without echoing the token; preserve existing sanitized auth/validation errors. Revoke/account deletion clear tokens. A delayed provider-invalid response clears only the token actually attempted, never its replacement.
3. Use FCM HTTP v1 from the existing server push adapter boundary. Recommend a dedicated service account with only the required FCM sending permission; supply its credential file through deployment secret storage, never the repo or mobile app. Exchange a library-signed service-account assertion for a short-lived OAuth access token with the Firebase messaging scope; cache only in server memory until expiry, coordinate refresh, and redact all credentials and provider responses. Google's [HTTP v1 authorization documentation](https://firebase.google.com/docs/cloud-messaging/send/v1-api) specifies this flow.
4. Recommend `jsonwebtoken` for standard RS256 assertion signing plus the existing server `reqwest` dependency for OAuth/FCM calls. Its [EncodingKey API](https://docs.rs/jsonwebtoken/latest/jsonwebtoken/struct.EncodingKey.html) supports RSA PEM keys. This is a proposed crypto dependency requiring Accepted authority and WF-018 license, maintenance, advisory and feature/backend vetting before a version is pinned; do not implement signing primitives. It is separate from Relay's session-token format. Missing credentials or provider failure must not become no-op publish success. Preserve existing outbox retry/dead-letter handling and content-free payloads.

Implementation scope includes shared HTTP DTOs/path docs and contract tests, device service/ports/PostgreSQL adapter, authenticated route, network/core/handwritten bridge and mobile token lifecycle, deployment credential instructions, and outbox adapter/tests. Verify cross-device denial, revoke/rotation races, invalid token removal, validation, OAuth refresh failure, no-op failure, and payload/log redaction. Push taps call `resume()`; APNs support and real-device evidence remain later work.

## Consequences

- **Positive:** Uses existing device columns, ownership boundaries and outbox; repeated registration is safe and FCM credentials remain server-only.
- **Negative:** Adds credential provisioning, OAuth caching and a reviewed signing dependency. FCM-first does not complete G1, which also needs APNs real-device evidence.

## Alternatives considered

- **Device-ID endpoint (`PUT /v1/devices/{id}/push-token`):** Supports other-device management but needs extra authorization and is unnecessary for token rotation on the caller's device.
- **POST registration plus DELETE clearing:** Clear separation of verbs, but more routes and less direct replacement semantics than PUT.
- **Google auth library / ADC or workload identity:** Avoids local key management on supported hosting; prefer reconsideration once Q4 selects hosting. A vetted Rust auth library is an alternative to explicit JWT/OAuth orchestration, with a larger dependency surface.
- **`ring` or `rsa` primitives directly:** Standard primitives are available, but assembling assertion signing and encoding adds security-sensitive code; prefer a JWT library. Legacy FCM server keys are not the proposed HTTP v1 authentication model.

## Revisit when

Hosting Q4 permits managed identity, signing-library vetting fails, APNs integration begins, or device-token validation/provider semantics require different limits.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`, `DEC-011`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-029`, `SEC-031`, `SEC-032`)
- `docs/governance/06_client_engine.md` (`CE-042`, `CE-047`)
- `docs/governance/13_workflow.md` (`WF-014`, `WF-017`, `WF-018`, `WF-019`, `WF-034`)
- `docs/governance/12_release_gates.md` (`REL-011`, `REL-047`)
