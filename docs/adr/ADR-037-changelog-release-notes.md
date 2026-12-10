# ADR-037: Changelog as Android Release Notes

- **Status:** Accepted (owner, 2026-12-11)
- **Date:** 2026-12-11
- **Deciders:** project owner

## Context

ADR-033 explicitly requires `gh release create --generate-notes`. Maintained release notes need a reviewable source and a missing section should stop a release before the build.

## Decision

Propose amending ADR-033 to replace generated notes with the matching non-empty `CHANGELOG.md` version section. The Android release workflow checks the section before building and supplies it as the release body. All other ADR-033 requirements remain unchanged.

## Consequences

- **Positive:** Notes are reviewed with the release and missing notes fail early.
- **Negative:** Maintainers must keep the changelog current; GitHub's generated PR list is no longer the release body.

## Alternatives considered

- Keep GitHub-generated notes: follows ADR-033 but does not use the curated changelog.
- Append generated notes: adds two sources and does not provide a single curated release body.

## Revisit when

Distribution moves away from private Android releases.

## Related rules

- [Decision governance](../governance/01_decision_governance.md) (`DEC-001`); [workflow](../governance/13_workflow.md) (`WF-035`); [ADR-033](ADR-033-android-tls-roots-and-release-pipeline.md).
