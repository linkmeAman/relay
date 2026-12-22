# ADR-023: Email-Verified Registration and Account Recovery

- **Status:** Superseded by [ADR-050](ADR-050-uniform-handle-conflict.md) and [ADR-051](ADR-051-mailbox-holder-password-at-verification.md) (listed clauses only; the rest stays in force)
- **Date:** 2026-12-07
- **Deciders:** project owner
- **Amended by:** ADR-031 (codes replace tokens)

## Context

`prj-docs/01_project_plan.md` §11 Open Question 1 (`DEC-022`, `REL-014`) left registration identity open between handle + password only versus email or phone verification, noting its impact on abuse controls and account recovery. `DEC-022` and `REL-014` require an `Accepted` ADR resolving Open Question 1 before Gate `G2` closes, and `server/relay-server` identity schema and authentication endpoints depend on this commitment.

## Decision

Adopt **handle + password + verified email** as Relay's registration identity model, resolving Open Question 1:

- **Handle policy:** 3..=32 ASCII characters matching `[a-z0-9_]`, stored lowercase and unique (`users.handle`).
- **Email policy:** Stored as given; uniqueness enforced on `lower(email)`; basic syntax validation only (`local@domain` with a `.` in `domain`). A user's email address is never shown to other users (`SEC-001` / privacy).
- **Password policy:** Length 10..=128 characters (Unicode scalar count), with no composition rules (NIST-style).
- **Email verification flow (MVP):** Registration creates an unverified user and sends a verification link valid for **24 hours**. Login requires a verified email (`email_verified_at` set). Registering with a duplicate email returns `202` without sending an email to prevent account enumeration; duplicate handle returns `409 handle_taken`.
- **Password reset flow (MVP):** Password reset requests always return `202` without enumeration and send a reset link valid for **1 hour**. Confirming a password reset sets the new password hash and revokes **all** sessions of the user.
- **Verification and reset tokens:** Single-use, **32 random bytes** encoded as **base64url**, and stored server-side only as **SHA-256 hashes** (`email_tokens.token_hash`, `purpose in ('verify_email', 'reset_password')`, `expires_at`, `used_at`).
- **Email transport:** Sent via SMTP (`lettre` behind an `EmailSender` port; `ADR-024`), using Mailpit in local development.

## Consequences

*(Maps from `doc 02 §4` Trade-offs.)*

- **Positive:** Resolves Open Question 1 before Gate `G2` (`DEC-022`, `REL-014`); provides self-service password reset with full session revocation; avoids phone-number PII and SMS provider costs; protects against account enumeration on registration and reset requests using non-enumerating `202` responses and hashed single-use tokens.
- **Negative:** Introduces a **new external service** (SMTP provider, `DEC-006`) whose production provider must be selected and verified before Gate `G7` (record in `docs/gates/G7.md` evidence); requires **Mailpit** for local development; requires **rate limits on email sends** landing with Gate `G4` hardening (`SEC` rate-limit rules, `REL-023`); adds user email addresses as PII subject to **GDPR / privacy-law review** before Gate `G8` (`REL-048`, alongside `ADR-022` account deletion).

## Alternatives considered

- **Handle + password only:** Zero external dependencies and minimal onboarding friction, but provides no self-service account recovery path and weak friction against automated account creation.
- **Phone number + SMS verification:** Strong abuse resistance and familiar mobile onboarding, but introduces an SMS provider dependency, ongoing per-message cost, regional delivery failures, and sensitive phone-number privacy exposure.

## Revisit when

- Production abuse or deliverability needs require an additional verification or MFA factor, or
- Before Gate `G8` (public non-tester release) during the mandatory GDPR/privacy review (`REL-048`), if email retention or account-deletion semantics require adjustment.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-006`, `DEC-022`)
- `docs/governance/04_backend.md` (`BE`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-002`, `SEC-003`, `SEC-018`, `SEC-019`)
- `docs/governance/12_release_gates.md` (`REL-014`, `REL-048`)
