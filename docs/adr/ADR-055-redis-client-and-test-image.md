# ADR-055: Redis client and pinned test image

- **Status:** Accepted
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

[The technology stack](../../prj-docs/03_technology_stack.md) identifies the async `redis` crate for evaluation and testcontainers for real Redis tests. [ADR-049](ADR-049-redis-for-ephemeral-state-with-interim-in-process-rate-limit-counters.md) selects Redis for ephemeral state, never as authority. Revocation needs async pub/sub and reproducible integration tests need a fixed image.

Registry metadata checked on 2026-12-23 identifies `redis` 1.8.5 as the latest stable release, BSD-3-Clause licensed, with Rust 1.88 minimum versus the workspace's 1.100. Its regular releases and approximately 45 million recent downloads indicate active use; OSV listed no advisory for the crate on that date. The 2.0 release candidate is not selected. Android/iOS support remains to be reviewed under `WF-018`, although this dependency is server-only.

## Decision

Declare `redis` with version requirement `=1.8.5` in workspace dependencies, `default-features = false` and `features = ["tokio-comp"]`; only `relay-server` may use it. Retain the existing `deny.toml` `redis` wrapper restricting its direct parent to `relay-server`, and commit the application lockfile. The selected feature enables async support without the default ACL, streams, geospatial, script and bigint features. It enables no TLS feature.

Add a crate-scoped `deny.toml` licence exception for `xxhash-rust` under `BSL-1.0`; do not widen the global allow list. The other identified new dependencies offer MIT or Apache-2.0 (and `arcstr` also offers Zlib). Review the resolved dependency graph and licences in the implementation PR.

Pin both integration tests and [compose.yml](../../infrastructure/docker/compose.yml) to `docker.io/library/redis:7.4-alpine@sha256:7f7d30b7fdd09467bac58198a1f166dd69789d348d4fe859cccb20e0cf287fbe`. Registry metadata records the image as updated 2026-11-12 for amd64 and arm64; the same digest was reported for `7-alpine` and cached locally on the dev Mac.

Before the first Redis PR merges, demonstrate binary size impact, ordered message handling while commands are pending, cancellation and shutdown, and passing `cargo deny check` and `cargo audit`. Document the dependency review required by `WF-018`, including platform support and current advisories. These properties are not yet proven. Plaintext Redis is restricted to loopback connections in local development and automated test harnesses under SEC-023. Every deployed environment requires TLS; decide and enable Redis TLS before deployment.

## Consequences

- **Positive:** A single client and immutable image make dependency and container evidence reproducible.
- **Negative:** Redis 7.4 is available under RSALv2 or SSPLv1, neither an open-source licence. Ordinary use and tests are permitted; providing Redis itself as a managed service has restrictions under RSALv2 and SSPLv1 imposes source-disclosure conditions for service offerings. Image and dependency updates need review, and the exception adds licence-policy maintenance.

## Alternatives considered

- **Redis 7.2:** BSD-3-Clause licensed, but older than the selected 7.4 image and its current local compose version.
- **Valkey:** An open-source alternative, but changes the selected Redis server and needs separate compatibility and operational review.
- **Another Redis client:** Deferred; the stack already names `redis` for evaluation and another choice needs demonstrated advantages.
- **Floating image tag:** Rejected because the same configuration can resolve to different images.

## Revisit when

The client becomes unmaintained, fails security or feature review, materially increases size, or the image needs a security or compatibility update. Decide and enable Redis TLS before deployment.

## Related rules

- [Decision governance](../governance/01_decision_governance.md): `DEC-001`.
- [Architecture](../governance/02_architecture.md): `ARC-001`.
- [Backend](../governance/04_backend.md): `BE-031`, `BE-032`.
- [Security](../governance/09_security_privacy.md): `SEC-001`, `SEC-011`, `SEC-012`, `SEC-023`.
- [Testing](../governance/10_testing_quality.md): `TST-009`.
- [Workflow](../governance/13_workflow.md): `WF-017`, `WF-018`, `WF-019`, `WF-020`, `WF-021`, `WF-023`.
