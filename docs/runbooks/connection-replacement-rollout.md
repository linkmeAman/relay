# Rollout and rollback of close code 4012

Before deploying any server that emits `4012`, verify that every phone and CLI in use handles `4012`: it retains credentials, stops automatic replacement retries and continues to enforce revocation. Alternatively, use a verified version-aware rollout meeting the same ADR-040 compatibility requirements. The observed old-client contention is a compatibility failure; an unknown close code alone is not evidence of safety. Do not deploy until the inventory is complete and the selected rollout is verified.

1. Establish the approved client builds from tested source revisions and retained release artifacts. For each phone, check Relay Settings for its version and match the installed build to an approved artifact; `dev` is not sufficient identification. For each CLI, identify the installed executable and compare its hash with an approved tested artifact (the CLI does not expose a version command). Record the version/build and verification outcome below; resolve unknown or unverified installations before enabling the code. Do not record names, addresses, credentials or device identifiers.
2. Record the compatibility test results and the server artifact and rollback target in the deployment record. Verify the inventory again when clients or the rollout population change. If using version-aware rollout, record how every incompatible client is prevented from receiving `4012` and the evidence that this works.
3. Deploy using the established deployment procedure. Monitor aggregate close attempts, deadline expirations and durations, and investigate recovery failures. Do not record personal data in the inventory or metrics.
4. If compatibility or recovery fails, stop the rollout and restore the previously verified server deployment using its deployment procedure. Confirm readiness and connectivity, check aggregate close outcomes, and reassess the inventory and compatibility evidence before retrying. A server rollback must retain the revocation `4002` contract; verify the chosen rollback target does so.

| Anonymous inventory row | Client type (phone/CLI) | Version/build or artifact hash | Verified compatible? | Checked at deployment |
|---|---|---|---|---|
| 1 | | | | |
