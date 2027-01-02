# Security and privacy

**Scope:** Security and privacy requirements for Relay clients, server, dependencies, and release review.

## Observability

### SEC-001 — Observability redaction
- **Level:** MUST NOT
- **Rule:** Logs, traces and metrics MUST NOT contain message bodies, tokens, push tokens or keys; a redaction layer MUST enforce this.
- **Why:** Sensitive data must not escape through telemetry.
- **Source:** doc 03 §6; GOV
- **Enforced by:** test:telemetry_redaction
- **Gate:** G2

## Authentication and sessions

### SEC-002 — Password hashing
- **Level:** MUST
- **Rule:** Password hashes MUST use Argon2id tuned to roughly 100–250 ms on target hardware and run in `spawn_blocking`.
- **Why:** Protects passwords without blocking async workers.
- **Source:** doc 03 §6; ADR-003
- **Enforced by:** test:password_hashing; review:Is the cost measured on target hardware?
- **Gate:** G2

### SEC-003 — Login response and comparisons
- **Level:** MUST
- **Rule:** Login MUST return uniform responses for unknown users and wrong passwords and use constant-time comparisons.
- **Why:** Avoids distinguishable authentication outcomes.
- **Source:** doc 03 §6
- **Enforced by:** test:login_uniformity; review:Are secret comparisons constant-time?
- **Gate:** G2

### SEC-004 — Access token claims and lifetime
- **Level:** MUST
- **Rule:** Access tokens MUST be signed, expire after 15 minutes, and contain `user_id`, `device_id`, and `session_id`.
- **Why:** Binds short-lived access to a session and device.
- **Source:** doc 03 §6
- **Enforced by:** test:access_token_claims_and_expiry
- **Gate:** G2

### SEC-005 — Refresh token protection
- **Level:** MUST
- **Rule:** Refresh tokens MUST be opaque, expire after 30 days, and be stored hashed at rest.
- **Why:** Limits exposure of long-lived credentials.
- **Source:** doc 03 §6; ADR-017
- **Enforced by:** test:refresh_token_storage_and_expiry
- **Gate:** G2

### SEC-006 — Refresh family rotation
- **Level:** MUST
- **Rule:** Refresh tokens MUST rotate on each use and reuse of a rotated token MUST revoke the entire family, except for a retry that ADR-081 allows: within five minutes of the rotation and only while its successor was never used. A replaced successor MUST NOT authorize anything, and presenting its refresh token MUST revoke the family.
- **Why:** Detects and contains stolen refresh tokens.
- **Source:** ADR-017; ADR-081
- **Enforced by:** test:refresh_family_reuse
- **Gate:** G2

### SEC-007 — Signing key rotation
- **Level:** MUST
- **Rule:** Signing key rotation MUST use key IDs (`kid`) and have a documented runbook.
- **Why:** Allows signing keys to be rotated safely.
- **Source:** doc 03 §6
- **Enforced by:** test:signing_key_rotation; review:Does the runbook describe rotation?
- **Gate:** G2

### SEC-008 — WebSocket upgrade credentials
- **Level:** MUST
- **Rule:** Mobile WebSocket upgrades MUST send `Authorization: Bearer <access token>`; browser or WebView clients MUST obtain a single-use 30-second ticket over HTTPS and present it on upgrade.
- **Why:** Authenticates each client using its supported transport.
- **Source:** ADR-017
- **Enforced by:** test:websocket_upgrade_auth
- **Gate:** G2

### SEC-009 — No query-string tokens
- **Level:** MUST NOT
- **Rule:** WebSocket authentication tokens MUST NOT appear in query strings.
- **Why:** URLs can leak credentials.
- **Source:** ADR-017
- **Enforced by:** test:websocket_query_token_rejected
- **Gate:** G2

### SEC-010 — In-band access refresh
- **Level:** MUST
- **Rule:** Before access-token expiry the client MUST send an in-band `auth.refresh` with a new token; the server MUST allow a 30-second grace then close with 4001. The grace MUST NOT extend work or delivery after the ADR-054 current check fails or times out.
- **Why:** Renews connections without leaving expired credentials active indefinitely.
- **Source:** ADR-017; ADR-054
- **Enforced by:** test:websocket_refresh_grace
- **Gate:** G2

### SEC-011 — Revocation control
- **Level:** MUST
- **Rule:** Device or session revocation MUST set `revoked_at` and publish a control message on `user:{id}`; on notification gateways MUST immediately stop work on matching connections and initiate closure, attempting `4002` when the sink remains usable. Delivery is best effort: gateways MUST drop the socket and remove registry/closing-set ownership within ADR-052's single 2-second deadline from the earliest close trigger or closing-set entry (normal scheduling latency excluded), forcing transport drop on expiry without restarting the deadline, and reject revoked credentials on subsequent authentication or refresh.
- **Why:** Revocation reaches active connections.
- **Source:** ADR-017; ADR-052; ADR-054; ADR-055
- **Enforced by:** test:session_revocation_control; review:Are Redis publication on `user:{id}` and the multi-instance revocation test implemented (neither exists yet, both outstanding)?; review:Does P2 provide ADR-052 blocked-sink forced-drop and registry/closing-set cleanup tests within the single 2-second deadline (coverage outstanding)?
- **Gate:** G2

The existing `session_revocation_control` tests cover only in-process writable-sink revocation and credential rejection; Redis publication on `user:{id}` and the multi-instance revocation test do not exist yet and remain outstanding, as does ADR-052 blocked-sink deadline/ownership-cleanup coverage in P2. Redis revocation must use ADR-054's limits and ADR-055's client and pinned image; neither implementation nor evidence of those properties exists yet.

### SEC-012 — Redis outage revocation
- **Level:** MUST
- **Rule:** When Redis is unavailable, revocation MUST take effect at the next token refresh, at most 15 minutes later; the server MUST begin the PostgreSQL current check 3 seconds before token expiry with a 1-second total timeout including pool acquisition. On current-check failure or timeout it MUST stop work and delivery, leaving two seconds for ADR-052's socket deadline.
- **Why:** Records the accepted delayed-revocation trade-off.
- **Source:** ADR-017; ADR-052; ADR-054
- **Enforced by:** test:revocation_during_redis_outage; review:Does evidence cover the pre-expiry check, pool-inclusive timeout, fail-closed work and delivery stop, and ADR-052 closure (coverage outstanding)?
- **Gate:** G2

### SEC-013 — Device session management
- **Level:** MUST
- **Rule:** The server MUST provide device-list and device-revoke endpoints and close live connections on revocation.
- **Why:** Lets users inspect and revoke sessions.
- **Source:** doc 03 §6
- **Enforced by:** test:device_list_and_revoke
- **Gate:** G2

## Authorization

### SEC-014 — Conversation authorization
- **Level:** MUST
- **Rule:** The server MUST check membership for every conversation operation, including sync and read markers.
- **Why:** Conversation access is enforced at the trust boundary.
- **Source:** doc 03 §6
- **Enforced by:** test:conversation_membership_per_operation
- **Gate:** G2

### SEC-015 — Authorization negative cases
- **Level:** MUST
- **Rule:** Authorization tests MUST cover non-members, revoked devices, and deleted users for every conversation operation.
- **Why:** Exercises all required denial cases.
- **Source:** doc 03 §6
- **Enforced by:** test:authorization_per_operation
- **Gate:** G2

### SEC-016 — Client controls are not authorization
- **Level:** MUST
- **Rule:** The server MUST authorize operations even when clients hide unavailable actions.
- **Why:** Untrusted clients can bypass presentation controls.
- **Source:** doc 02 §7
- **Enforced by:** test:server_authorization; review:Are hidden actions independently authorized by the server?
- **Gate:** G2

### SEC-017 — Server authorization boundary
- **Level:** MUST NOT
- **Rule:** Server authorization logic MUST NOT be shared with untrusted clients.
- **Why:** Keeps authoritative policy on the server.
- **Source:** doc 02 §7; doc 04 §4
- **Enforced by:** review:Is server authorization code kept out of clients?
- **Gate:** G2

## Rate limits

### SEC-018 — Login rate limit
- **Level:** MUST
- **Rule:** Login MUST be limited to 10 attempts per 15 minutes per `(handle, IP)`, with increasing delay.
- **Why:** Limits credential guessing.
- **Source:** doc 03 §6; ADR-047
- **Enforced by:** test:login_rate_limit
- **Gate:** G4

### SEC-019 — Registration rate limit
- **Level:** MUST
- **Rule:** Registration MUST be limited to 5 per hour per IP.
- **Why:** Limits registration abuse.
- **Source:** doc 03 §6
- **Enforced by:** test:registration_rate_limit
- **Gate:** G4

### SEC-020 — Message rate limit
- **Level:** MUST
- **Rule:** `message.send` MUST use a per-user token bucket with burst 20 and refill 5 per second.
- **Why:** Limits message flooding.
- **Source:** doc 03 §6
- **Enforced by:** test:message_send_rate_limit
- **Gate:** G4

### SEC-021 — WebSocket connection rate limit
- **Level:** MUST
- **Rule:** WebSocket connects MUST be limited to 20 per minute per IP and at most 5 active devices per user.
- **Why:** Limits connection abuse and device count.
- **Source:** doc 03 §6
- **Enforced by:** test:websocket_connection_limits
- **Gate:** G4

### SEC-022 — Frame rate limit
- **Level:** MUST
- **Rule:** Inbound frames MUST be limited to 50 per second sustained per connection, with burst 100.
- **Why:** Bounds per-connection traffic.
- **Source:** doc 03 §3; doc 03 §6
- **Enforced by:** test:frame_rate_limit
- **Gate:** G4

## Data protection

### SEC-023 — Transport encryption
- **Level:** MUST
- **Rule:** Connections MUST use TLS in every deployed environment; only local development and automated test harnesses may use plaintext loopback connections (see 06_client_engine.md, CE rules). Redis TLS MUST be decided and enabled before deployment; ADR-055's selected client features enable no TLS. Arena's local connections use Noise instead of TLS under ADR-085.
- **Why:** Protects data in transit.
- **Source:** doc 03 §6; ADR-013; ADR-055; ADR-085
- **Enforced by:** review:Do all connections use TLS?
- **Gate:** G2

### SEC-024 — Certificate pinning
- **Level:** MUST NOT
- **Rule:** MVP clients MUST NOT use certificate pinning unless an ADR authorizes it after weighing rotation risk.
- **Why:** Avoids deployment lockout from unsafe certificate rotation.
- **Source:** doc 03 §6; GOV
- **Enforced by:** review:Is pinning absent or authorized by an ADR weighing rotation risk?
- **Gate:** G6

### SEC-025 — Server encryption at rest
- **Level:** MUST
- **Rule:** Server disks and backups MUST be encrypted.
- **Why:** Protects stored data and backups.
- **Source:** doc 03 §6; ADR-013
- **Enforced by:** review:Are server disks and backups encrypted?
- **Gate:** G2

### SEC-026 — Device database encryption
- **Level:** MUST
- **Rule:** The device database MUST use SQLCipher, with its key generated on first run, stored in Keychain or Keystore and passed to the engine at initialization. On Apple platforms `relay-storage` MUST use the CommonCrypto-backed `bundled-sqlcipher` build; on Android it MUST use `bundled-sqlcipher-vendored-openssl` (OpenSSL compiled from source and statically linked) as the SQLCipher crypto provider only (ADR-026), while network TLS remains rustls-only (SEC-023, CE-048).
- **Why:** Protects device data at rest with a verified per-platform SQLCipher crypto provider.
- **Source:** ADR-010; doc 03 §8; ADR-026
- **Enforced by:** test:device_database_key_storage; review:Is SQLCipher enabled with the platform-approved crypto provider (ADR-026)?
- **Gate:** G5

### SEC-027 — Mobile refresh token
- **Level:** MUST
- **Rule:** Mobile refresh tokens MUST be stored in Keychain or Keystore through secure storage.
- **Why:** Protects persistent session credentials.
- **Source:** doc 03 §6; GOV
- **Enforced by:** test:mobile_refresh_token_storage
- **Gate:** G6

### SEC-028 — Mobile access token
- **Level:** MUST
- **Rule:** Mobile access tokens MUST be kept in engine memory only.
- **Why:** Avoids persisting short-lived credentials.
- **Source:** GOV
- **Enforced by:** review:Is the access token held only in engine memory?
- **Gate:** G6

### SEC-029 — Push content
- **Level:** MUST NOT
- **Rule:** Push payloads MUST NOT contain message content.
- **Why:** Push providers must not receive message content.
- **Source:** ADR-011; ADR-013
- **Enforced by:** test:push_payload_privacy
- **Gate:** G4

### SEC-030 — Parameterized queries
- **Level:** MUST
- **Rule:** SQL queries MUST be parameterized.
- **Why:** Prevents user input from becoming SQL syntax.
- **Source:** doc 03 §6
- **Enforced by:** review:Are SQL queries parameterized?
- **Gate:** G2

### SEC-031 — Payload validation
- **Level:** MUST
- **Rule:** Payload size and type limits MUST be enforced before parsing where possible; frames MUST NOT exceed 64 KiB and message bodies MUST NOT exceed 8 KiB.
- **Why:** Bounds untrusted input before processing.
- **Source:** doc 03 §3; doc 03 §6
- **Enforced by:** test:payload_size_and_type_limits; review:Are limits checked before parsing where possible?
- **Gate:** G2

### SEC-032 — Secret placement
- **Level:** MUST NOT
- **Rule:** Secrets MUST NOT be committed to source control or embedded in mobile binaries.
- **Why:** Avoids distributing credentials.
- **Source:** doc 03 §6
- **Enforced by:** ci:secret_scanning; review:Are mobile binaries free of secrets?
- **Gate:** G0

### SEC-033 — Startup configuration
- **Level:** MUST
- **Rule:** Configuration MUST be validated at startup.
- **Why:** Rejects invalid configuration before serving requests.
- **Source:** doc 03 §6
- **Enforced by:** test:startup_config_validation
- **Gate:** G2

## Privacy and retention

### SEC-034 — No server message-text features
- **Level:** MUST NOT
- **Rule:** MVP server features MUST NOT depend on reading message text, including server-side search, link previews, or content moderation.
- **Why:** Preserves the E2EE-ready boundary.
- **Source:** ADR-013
- **Enforced by:** review:Does any server feature depend on reading message text?
- **Gate:** G2

### SEC-035 — Ciphertext-ready storage
- **Level:** MUST
- **Rule:** Messages MUST store `body` as `bytea` and retain `content_type` so ciphertext can replace plaintext later.
- **Why:** Keeps the storage model E2EE-ready.
- **Source:** ADR-013
- **Enforced by:** review:Does the message schema preserve bytea body and content type?
- **Gate:** G2

### SEC-036 — Opaque protocol payload
- **Level:** MUST
- **Rule:** The protocol envelope MUST separate server-visible routing metadata from the payload, which MUST remain opaque to protocol code.
- **Why:** Prevents protocol handling from depending on plaintext.
- **Source:** ADR-013
- **Enforced by:** test:opaque_protocol_payload; review:Are routing metadata and payload separated?
- **Gate:** G2

### SEC-037 — Account deletion
- **Level:** MUST
- **Rule:** Account deletion MUST revoke sessions, remove credentials, devices, and push tokens, keep the `users` row as a tombstone (releasing the handle and displaying `"Deleted user"`), and park the deleted user's sent messages rather than hard-deleting them within 30 days.
- **Why:** Terminates account access immediately while preserving counterpart conversation history under `ADR-022` parked deletion.
- **Source:** doc 03 §7; ADR-019; ADR-022
- **Enforced by:** test:account_deletion
- **Gate:** G7

Retention follows `11_operations.md` (OPS rules).

### SEC-038 — Deleted-user history decision
- **Level:** MUST
- **Rule:** Counterpart history for a deleted user MUST follow `ADR-022` (Open Question 2 resolved at `G0`): sent messages remain parked in counterpart history with `"Deleted user"` attribution (and `"Message deleted"` placeholder where deleted), with GDPR/erasure compliance reviewed before `G8`.
- **Why:** Implements the owner's `ADR-022` resolution of Open Question 2 while preserving the mandatory `G8` privacy-law review.
- **Source:** doc 01 §11; ADR-019; ADR-022; GOV
- **Enforced by:** gate-review:G7; gate-review:G8
- **Gate:** G7

## Cryptography

### SEC-039 — No custom cryptography
- **Level:** MUST NOT
- **Rule:** Implementations MUST NOT create custom cryptographic primitives or protocols; they MUST use established, audited libraries and protocols. Arena's local connections use the `snow` library, which has had no formal audit, under ADR-085.
- **Why:** Cryptographic design requires audited implementations.
- **Source:** ADR-012; doc 04 §3; ADR-085
- **Enforced by:** review:Are cryptographic libraries and protocols established and audited?
- **Gate:** G2

### SEC-040 — E2EE crypto boundary
- **Level:** MUST
- **Rule:** `relay-crypto` MUST be created only when E2EE work starts; evaluated implementations MUST be audited and their licenses reviewed before coding.
- **Why:** Keeps crypto work behind a vetted boundary.
- **Source:** ADR-013; doc 04 §3
- **Enforced by:** review:Is relay-crypto limited to E2EE and are implementations and licenses reviewed?
- **Gate:** G8

## Supply chain

### SEC-041 — Rust dependency checks
- **Level:** MUST
- **Rule:** CI MUST run `cargo deny` for licenses, banned crates and sources and `cargo audit` for advisories.
- **Why:** Detects dependency policy violations.
- **Source:** doc 03 §6
- **Enforced by:** ci:cargo-deny; ci:cargo-audit
- **Gate:** G0

### SEC-042 — Pinned toolchain and lockfiles
- **Level:** MUST
- **Rule:** The Rust toolchain MUST be pinned and the Rust lockfile and Dart `pubspec.lock` MUST be committed.
- **Why:** Makes builds reproducible.
- **Source:** doc 03 §6; GOV
- **Enforced by:** review:Are the toolchain and both lockfiles committed?
- **Gate:** G0

### SEC-043 — Dependency review
- **Level:** MUST
- **Rule:** New dependencies MUST be reviewed before acceptance.
- **Why:** Makes dependency risks visible.
- **Source:** doc 03 §6
- **Enforced by:** review:Was each new dependency reviewed?
- **Gate:** G0

### SEC-044 — Dart advisory review
- **Level:** MUST
- **Rule:** Each release MUST review `flutter pub outdated` output and Dart dependency advisories.
- **Why:** Identifies outdated or vulnerable Dart dependencies.
- **Source:** GOV
- **Enforced by:** gate-review:G7; review:Were flutter pub outdated and Dart advisories reviewed for this release?
- **Gate:** G7

## Mobile hardening

### SEC-045 — Release obfuscation
- **Level:** SHOULD
- **Rule:** Mobile release builds SHOULD use `--obfuscate --split-debug-info`.
- **Why:** Raises the cost of inspecting release binaries while retaining debug symbols.
- **Source:** GOV
- **Enforced by:** review:Does the release build use both flags, or explain the deviation?
- **Gate:** G6

### SEC-046 — Release PII logging
- **Level:** MUST NOT
- **Rule:** Mobile release builds MUST NOT emit debug logs containing PII.
- **Why:** Avoids leaking personal data through device logs.
- **Source:** GOV
- **Enforced by:** test:release_logging_privacy; review:Are release debug logs free of PII?
- **Gate:** G6

## Review and waivers

### SEC-047 — Pre-deployment security review
- **Level:** MUST
- **Rule:** The G7 pre-deployment security review MUST cover the security checklist in doc 03 §6 and record evidence for each item.
- **Why:** Makes the required security review auditable.
- **Source:** doc 01 §4; doc 03 §6; GOV
- **Enforced by:** gate-review:G7
- **Gate:** G7

### SEC-048 — No security waivers
- **Level:** MUST NOT
- **Rule:** SEC MUST rules MUST NOT receive waivers.
- **Why:** Security requirements cannot be waived.
- **Source:** GOV
- **Enforced by:** review:Does the waiver register exclude SEC MUST rules?
- **Gate:** G0

## Parked deletion

### SEC-049 — Parked message body protection and sender-only restore
- **Level:** MUST
- **Rule:** Parked message bodies MUST remain encrypted at rest and MUST be excluded from logs and analytics; restore (un-parking) MUST be restricted to the sender only and MUST be audited.
- **Why:** Protects parked message content from unauthorized exposure and ensures restore privileges cannot be abused without an audit trail.
- **Source:** ADR-022
- **Enforced by:** test:parked_message_restore_auth; review:Are parked message bodies encrypted at rest, excluded from logs/analytics, and restorable only by the sender with audit logging?
- **Gate:** G3

## New decisions introduced by this file

- SEC-001: Sensitive data must not escape through telemetry.
- SEC-024: Avoids deployment lockout from unsafe certificate rotation.
- SEC-027: Protects persistent session credentials.
- SEC-028: Avoids persisting short-lived credentials.
- SEC-038: Resolves Open Question 2 via ADR-022 (parked messages attributed to "Deleted user") with G8 GDPR/erasure review.
- SEC-042: Makes builds reproducible.
- SEC-044: Identifies outdated or vulnerable Dart dependencies.
- SEC-045: Raises the cost of inspecting release binaries while retaining debug symbols.
- SEC-046: Avoids leaking personal data through device logs.
- SEC-047: Makes the required security review auditable.
- SEC-048: Security requirements cannot be waived.
