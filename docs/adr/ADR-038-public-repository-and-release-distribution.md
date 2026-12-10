# ADR-038: Public Repository and Release Distribution

- **Status:** Accepted (owner, 2026-12-11)
- **Date:** 2026-12-11
- **Deciders:** project owner

## Context

The owner made the repository public on 2026-12-11. Source, history and release assets are world-readable. ADR-033 describes a private repository and private releases shared directly with testers.

## Decision

Release APKs remain GitHub **pre-releases** and are publicly downloadable. The build has no default server URL (`RELAY_DEFAULT_SERVER_URL` is empty), so a downloaded APK can reach the owner's server only if the owner shares its URL. The ADR-033 D1 limit of at most five named development testers is enforced by sharing the server URL, not the APK. Never post the tunnel URL, test accounts or test results in issues or pull requests. Verify the signer fingerprint through a separate trusted channel.

Upon acceptance, this ADR supersedes [ADR-033](ADR-033-android-tls-roots-and-release-pipeline.md) only for repository visibility and release distribution: its private-repository context, private-release and direct-sharing distribution statements, and rejected public-repository alternative. Everything else in ADR-033 stands. On acceptance, the owner adds “Partially superseded by ADR-038” to ADR-033's status line.

## Consequences

- **Positive:** Anyone can inspect the source and download the APKs.
- **Negative:** Source, release assets and commit author emails in the history are public. No secrets are committed: a history scan on 2026-12-11 found only test or placeholder values.

## Alternatives considered

- **Keep the repository private:** Restricts access to source and release assets; the owner has made the repository public.
- **Separate public binaries repository:** Makes binaries public while keeping source separate, but adds another repository to maintain.

## Revisit when

G4 stable hosting exists.

## Related rules

- [Decision governance](../governance/01_decision_governance.md) (`DEC-001`, `DEC-010`, `DEC-012`); [ADR-033](ADR-033-android-tls-roots-and-release-pipeline.md).
