# ADR-071: Account Response Timing
**Status:** Accepted (by the project owner, 2026-12-26)  
**Date:** 2026-12-26  
**Deciders:** Project owner

## Context
Account responses should be consistent across stored account states while preserving transactional correctness and bounded resource use.

## Decision
For registration, email verification, verification resend, password-reset request and password-reset confirmation, release each admitted response at the first 500 ms multiple after the request enters the route middleware **following completion** of the handler. Then add a random delay of 0 to 50 ms, drawn anew for each response from the server's secure random source and independent of the request, the account and the outcome. Apply both to every handler outcome. The fixed step carries the property; the random delay is an addition and never replaces it. Release database locks, connections and hashing permits before waiting. Account-independent admission refusals remain immediate.

Preserve the existing response contracts, error handling, transactions, code-attempt accounting and delivery behavior. This adds response scheduling to ADR-031’s HTTP surface and ADR-050/051’s observable behavior; it does not supersede their error handling. Admission limits require their own decision as specified by ADR-051.

Before anyone other than the project owner uses the server, implement this decision and verify the property under the documented workload and on the intended host. A failed or inconclusive result blocks access. Record aggregate boundary overruns without account identifiers or outcome labels.

## Consequences
Responses incur additional latency and waiting consumes resources. Timing consistency depends on workload and is supported by evidence for tested conditions, not guaranteed for all conditions.

## Alternatives considered
Background issuance changes acknowledgement and delivery behavior; common transaction shapes add work without covering every route; admission alone does not schedule responses; a random delay alone averages out over repeated measurements.

## Revisit when
Verification is inconclusive or fails, overruns increase, capacity or deployment topology changes, or response latency becomes unacceptable.

## Related rules
`DEC-001`, `DEC-011`, `BE-030`, `SEC-001`–`SEC-003`, `TST-003`, `TST-006`.
