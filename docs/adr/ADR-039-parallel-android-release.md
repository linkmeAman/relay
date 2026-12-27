# ADR-039: Parallel Android Release Builds

- **Status:** Accepted (owner, 2026-12-11); partially superseded by [ADR-074](ADR-074-in-app-updates.md) (release files)
- **Date:** 2026-12-11
- **Deciders:** project owner

## Context

The Android release takes about 18 minutes in one job. ADR-033 specifies one `cargo ndk` invocation for all three ABIs and a tag-triggered release; ADR-037 changes its release notes to the changelog, and ADR-038 changes distribution. Parallel ABI builds and an untagged rehearsal require partially superseding ADR-033. Existing mobile CI builds debug Rust, and the fast post-merge path does not run mobile CI on every main push, so neither guarantees a main-scoped release-profile cache.

## Decision

Upon acceptance, this ADR supersedes [ADR-033](ADR-033-android-tls-roots-and-release-pipeline.md) only for the release-workflow steps in Decision §3 that specify a single three-target `cargo ndk` command and single-job flow, and the tag-only trigger, which gains a `workflow_dispatch` dry run. Everything else in ADR-033, ADR-037 and ADR-038 stands. On acceptance, the owner adds “partially superseded by ADR-039” to ADR-033's status line.

- Validate the tag's main ancestry, pubspec version and non-empty changelog section first. Run an Android Rust matrix for `arm64-v8a`, `armeabi-v7a` and `x86_64` and Flutter analysis and tests concurrently after validation. Each matrix job builds its ABI with `cargo ndk` in the locked release profile and uploads its library as a short-lived artifact.
- Once all native builds pass, assemble their libraries under clean `jniLibs/<abi>/` directories, sign one universal APK, verify its signer, prepare the existing APK name and `SHA256SUMS.txt`, remove signing files even on failure, and upload the distribution artifact. Signing secrets are available only to this build job. Publish only after both the APK and Flutter checks pass, using the validated changelog notes and the existing pre-release flags. Grant contents write only to the publishing job.
- Allow manual dispatch from `main` with a `dry_run` boolean defaulting to true. Dispatch validates main and the pubspec's changelog section without comparing a tag; derive the APK version from pubspec. A dry run performs the full signed build and verification but never creates a release. A dispatch with `dry_run` false must not create a release without a validated matching tag; tag pushes retain the existing checks and publication behavior.
- Release jobs restore, but do not save, caches. A dedicated push-to-main warm-up builds each ABI in release mode and saves main-scoped Cargo registry/git and ABI-specific target caches keyed by runner, toolchain, ABI and `Cargo.lock`; it also warms the pinned cargo-ndk binary and Flutter SDK, pub and Gradle caches. Use first-party cache actions and existing actions only. Pub keys include `pubspec.lock`; native keys include relevant toolchain and NDK versions. Never restore PR-scoped caches in a release. Ensure SDK and Gradle action cache options do not save in release jobs; if their built-in caching cannot be made restore-only, restore their cache paths explicitly instead.

## Consequences

- **Positive:** ABI compilation overlaps Flutter checks, and trusted main caches can reduce repeated setup and compilation. A dispatch can measure the pipeline before tagging.
- **Negative:** Parallel runners and main warm-up builds consume more Actions time and cache storage. Artifacts and caches introduce transfer time and require careful trust, key and retention management. The target of 8–9 minutes cold is unverified.

## Alternatives considered

- **Keep the sequential workflow:** retains ADR-033 unchanged but leaves the observed release latency.
- **Split APKs or change release optimizations:** changes distributed artifacts or binary behavior and needs a separate owner decision and measurement.

## Revisit when

Measured cold or warm release timings, cache eviction, signing requirements, or distribution needs warrant a different design.

## Related rules

- [Decision governance](../governance/01_decision_governance.md) (`DEC-001`, `DEC-010`, `DEC-012`); [workflow](../governance/13_workflow.md) (`WF-011`, `WF-023`, `WF-035`); [security](../governance/09_security_privacy.md) (`SEC-032`); [ADR-033](ADR-033-android-tls-roots-and-release-pipeline.md), [ADR-037](ADR-037-changelog-release-notes.md), [ADR-038](ADR-038-public-repository-and-release-distribution.md).
