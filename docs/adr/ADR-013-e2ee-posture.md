# ADR-013: E2EE posture

- **Status:** Accepted
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

E2EE changes the schema, protocol, push, search, multi-device sync, and backup story. Building it in the MVP would dominate the schedule, while retrofitting is cheap if these constraints are respected now.

## Decision

The MVP is **not** end-to-end encrypted. It is **E2EE-ready**.
- Transport: TLS everywhere. Server storage: encrypted disks and encrypted backups. Device: SQLCipher.
- Messages are stored as `body bytea` plus `content_type`, so ciphertext can be dropped in later.
- The protocol envelope separates routing metadata (visible to the server) from the payload (opaque to protocol code).
- Push payloads contain no content.
- No server feature depends on reading message text (no server-side search, link previews, or content moderation in MVP).
- A `device_keys` table is added when E2EE work starts; device identity already exists.

**When E2EE starts:** evaluate audited implementations (for example libsignal or an MLS implementation such as OpenMLS), including licensing, and design multi-device key distribution and recovery before coding.

## Consequences

Not specified in source.

## Alternatives considered

- **End-to-end encryption in MVP:** Building it in the MVP would dominate the schedule, while retrofitting is cheap if these constraints are respected now. Audited implementations (for example libsignal or an MLS implementation such as OpenMLS) will be evaluated when E2EE starts.

## Revisit when

Privacy-first positioning is confirmed, or before any public (non-tester) release.

**Needs owner confirmation** (open question 3 in doc 01). Confirmed MVP posture at G0 (2026-12-07); re-evaluate at G8 (REL-045).

## Related rules

- `01_decision_governance.md`
- `05_protocol.md`
- `06_client_engine.md`
- `08_ui_design_and_decisions.md`
- `09_security_privacy.md`
- `12_release_gates.md`
