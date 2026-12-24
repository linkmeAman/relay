# ADR-010: Offline-first mobile data

- **Status:** Accepted; Superseded by [ADR-043](ADR-043-storage-recovery-policy.md) (only where recovery must stop and keep the damaged files instead of rebuilding, and for the reset the user confirms; the rest stays in force)
- **Date:** 2026-12-07
- **Deciders:** project owner (G0 sign-off)

## Context

Not specified in source.

## Decision

Persist outgoing messages locally before submission. The local database is a cache of server state plus the pending-send queue.

**Rules:**
- Local DB is encrypted with SQLCipher; key generated on first run and kept in Keychain/Android Keystore (accessed via the Dart side and passed to the engine at init).
- Local migrations are forward-only, embedded, run at engine init inside a transaction before any other access, and tracked in `PRAGMA user_version`.
- If the on-disk schema is newer than the app understands, refuse to open and surface a clear error; never downgrade silently.
- If migration or corruption recovery fails, export the pending-send table, recreate the DB, and resync from the server. Pending messages must never be dropped by a migration.
- Every historical schema version has a fixture used in migration tests.

## Consequences

Migration discipline and fixtures add work; the cache-rebuild escape hatch bounds the blast radius.

## Alternatives considered

Not recorded in source.

## Revisit when

Not specified in source.

## Related rules

- `05_protocol.md`
- `06_client_engine.md`
- `08_ui_design_and_decisions.md`
- `09_security_privacy.md`
- `10_testing_quality.md`
- `12_release_gates.md`
