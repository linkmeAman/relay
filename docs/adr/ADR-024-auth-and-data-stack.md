# ADR-024: Backend Authentication, Cryptography, and Data Stack

- **Status:** Superseded by [ADR-081](ADR-081-retryable-session-refresh.md) (only the clause that every reuse of an already-rotated refresh token revokes the family); the rest stays in force
- **Date:** 2026-12-07
- **Deciders:** project owner

## Context

`prj-docs/03_technology_stack.md` §1–§2 and §6 establish PostgreSQL with `sqlx` (offline checked queries), Argon2id password hashing in `spawn_blocking`, opaque 30-day hashed rotating refresh tokens (`ADR-017`), and short-lived signed access tokens (`jsonwebtoken` or a PASETO crate — left open to evaluate). `DEC-007` requires an `Accepted` ADR before adding framework-class database, cryptography, or authentication dependencies to `Cargo.toml`, and `ADR-023` introduces SMTP transactional email delivery behind a server port (`DEC-006`).

## Decision

Adopt the following backend authentication, cryptographic, time, and persistence stack inside `server/relay-server/`:

- **PostgreSQL & time types:** Use **`sqlx`** (`postgres`, `runtime-tokio`, `tls-rustls`, `uuid`, `time`, `migrate`, `macros`) with compile-time checked queries and committed offline metadata (`server/relay-server/.sqlx/`, `BE-035`), paired with **`time`** for timestamp serialization and arithmetic.
- **Password hashing:** Use **Argon2id** via the **`argon2`** crate with baseline OWASP parameters `m = 19456` KiB, `t = 2`, `p = 1`, tuned to 100–250 ms on target hardware (`SEC-002`), always executed inside `tokio::task::spawn_blocking` (`BE-030`, `ADR-003`).
- **Access tokens:** Use **PASETO v4.public** via **`pasetors`** signed with **Ed25519**. Tokens expire after **15 minutes** (`SEC-004`, `ADR-017`) and carry claims `sub` = `user_id`, `did` = `device_id`, `sid` = `session_id`, `exp`, and `iat`, with the signing key ID (`kid`) placed in the PASETO **footer** (`SEC-007`). The verifier keyring supports multiple `kid`s (active signing key + previous keys) for zero-downtime key rotation (`OPS-038`).
- **Refresh tokens:** Opaque **32 random bytes** encoded as **base64url** (`rand`, `base64`), stored as **SHA-256 hashes** (`sha2`), valid for **30 days** (`SEC-005`). Tokens rotate on every use; reuse of an already-rotated token revokes the entire token family (`family_id`, `SEC-006`, `ADR-017`).
- **Email delivery:** Use **`lettre`** (`tokio1-rustls-tls`, `smtp-transport`) over SMTP behind an `EmailSender` port (`ARC-012`, `ARC-019`), targeting **Mailpit** in local development.
- **Crate boundary:** Keep all database, SMTP, password-hashing, and token dependencies confined to `relay-server` (`ARC-011`, `ARC-013`).

## Consequences

*(Maps from `doc 02 §4` Trade-offs.)*

- **Positive:** PASETO v4.public Ed25519 eliminates the JWT algorithm-confusion vulnerability class by design; `sqlx` + `.sqlx/` offline metadata catches SQL/schema drift at compile time (`BE-035`); multi-`kid` verification keyrings support safe key rotation (`SEC-007`, `OPS-038`); `EmailSender` isolates SMTP transport behind a testable port (`ARC-012`).
- **Negative:** Requires maintaining `.sqlx/` offline query metadata when queries or migrations change (`BE-035`); `pasetors` has smaller ecosystem adoption than `jsonwebtoken`; requires key-ring config and a documented key-rotation runbook (`OPS-038`); pins `sqlx`, `time`, `argon2`, `pasetors`, `sha2`, `rand`, `base64`, and `lettre` (plus `testcontainers-modules` for tests) to supply-chain checks (`SEC-041`, `SEC-043`).

## Alternatives considered

- **JWT EdDSA via `jsonwebtoken`:** Broad industry ecosystem and third-party verifier interoperability, but rejected by the project owner in favor of PASETO v4.public because PASETO avoids the algorithm-confusion vulnerability class by construction.
- **`chrono` vs. `time`:** `chrono` is widely used in Rust, but `time` integrates directly with `sqlx`'s `time` feature with a smaller surface area and avoids `chrono`'s historical local-time soundness issues.
- **`bcrypt` / `scrypt`:** Well-known password KDFs, but not chosen because `doc 03 §6` and `SEC-002` standardize on memory-hard Argon2id (`argon2`).

## Revisit when

- Token format interoperability needs arise (e.g., third-party verifiers or external identity providers requiring standard JWT/OIDC tokens), or
- Target-hardware benchmarking at Gate `G4` or `G7` requires tuning Argon2id parameters within the `SEC-002` 100–250 ms budget.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-006`, `DEC-007`)
- `docs/governance/02_architecture.md` (`ARC-011`, `ARC-012`, `ARC-013`, `ARC-019`)
- `docs/governance/04_backend.md` (`BE-030`, `BE-035`)
- `docs/governance/09_security_privacy.md` (`SEC-002`, `SEC-003`, `SEC-004`, `SEC-005`, `SEC-006`, `SEC-007`, `SEC-039`, `SEC-041`, `SEC-043`)
- `docs/governance/11_operations.md` (`OPS-038`)
