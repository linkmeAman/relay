# ADR-052: Bound server WebSocket closure

- **Status:** Accepted
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)
- **Supersedes:** ADR-017, only its clause that gateways close matching connections with code `4002` immediately

## Context

A non-reading peer can block a close-frame send indefinitely. ADR-040 retains displaced connections in a closing set until replacement commit or task exit; a connection already blocked closing for another reason can remain there indefinitely. The tracked WebSocket drain can likewise stall. The connection actor can interrupt an ordinary write on a close signal, but then awaits the close send without a deadline.

`CE-013` defaults client shutdown to 5 seconds. `BE-034` and `OPS-018` require ordered drain and `4010`; `SEC-011` and `PRO-033` require immediate revocation and `4002`; `PRO-019` specifies the meanings of private close codes. Delivery of a frame to a non-reading or disconnected peer cannot be guaranteed.

## Decision

For ADR-017's revocation clause, closure still starts immediately with `4002`, the socket is dropped within 2 seconds, and delivery of `4002` to the peer is best effort; every other ADR-017 clause stands.

Use one server-side **2-second** deadline to finish each closure, measured from the earliest close trigger or entry into the closing set, whichever comes first. It includes interrupting any in-flight write, deciding the close code, attempting to send/flush the close frame, dropping the socket and removing registry/closing-set ownership. Do not wait for the peer's close response. On expiry, cancel the pending operation and drop the socket immediately; do not start a fresh deadline for another reason. The deadline must reach the socket owner in `serve_socket`, interrupt its pending socket operation, discard unsent queued items and drop the WebSocket. Drain must await both the actor and the socket-owner task. Registry locks guard only short, synchronous in-memory updates, are never held across an await or I/O, and count as scheduling latency; no production hook may delay closure. Normal scheduling latency is outside this elapsed-time guarantee.

Apply this to every path and reason, including `4001`, `4002`, `4003`, `4008`, `4009`, `4010`, `4012`, normal idle and peer-initiated closes. Preserve ADR-040's replacement/revocation ordering and close-code selection. Stop handling inbound work and scheduling outbound data as soon as closure starts. Ordinary outbound writes remain governed by close triggers, including the 60-second idle and overflow triggers, with no independent write deadline. Once a trigger fires, the 2-second bound includes abandoning any in-flight write. Tungstenite retains partially written bytes when a send is cancelled; flushing those bytes before a close frame also consumes the same deadline.

Attempt the applicable documented close code whenever the sink remains usable. Forced transport drop when delivery cannot complete within the deadline satisfies the closure requirements of `BE-034`, `OPS-018`, `SEC-011` and `PRO-033`, even if the peer never receives `4010` or `4002`; it changes those delivery expectations, not their code meanings. The affected governance wording is updated in a follow-up change (DEC-013). Readiness still becomes false before acceptance stops and drain closes sockets; tracked WebSocket tasks must finish. This bounds each socket's drain contribution, not unrelated HTTP or background work.

Revocation remains enforced server-side: persist revocation and publish its control message, stop work on matching connections immediately on notification, and reject revoked credentials on subsequent authentication or refresh. A lost `4002` cannot authorize further access; retain the existing at-most-15-minute access-token expiry fallback if Redis wake-up is unavailable. A client that receives the close follows its code; otherwise it sees an abnormal transport loss/EOF and follows its existing reconnect and authentication behavior. It may not immediately show sign-out or the original reason.

Two seconds is an initial server resource-budget choice, without measured close-latency evidence. The client's independent 5-second shutdown does not establish a server deadline. Validate this choice using close-duration and timeout measurements. It is a resource bound, not a promise that a mobile peer receives a frame. With a bounded connection arrival rate, closing-set occupancy is bounded by arrivals during the preceding 2 seconds (approximately connect rate × 2 seconds), plus scheduler/cleanup latency; bursts must be counted, not hidden by an average rate.

Record aggregate close attempts, deadline expirations and duration, labelled only by documented close reason and outcome; no identities, tokens, message content or other personal data. Add paused-time tests for completion before and expiry at the deadline for all reasons, including drain and revocation; blocked-sink tests must cover data writes, close sends, replacement after another close has begun, repeated displacement and closing-set cleanup without task aborts. Test a blocked real socket owner and verify drain awaits it. Test revocation races, subsequent rejection of revoked credentials, and successful close-code delivery when writable.

## Consequences

- **Positive:** Stalled peers cannot hold closing sockets or WebSocket drain indefinitely; revocation remains enforced independently of frame delivery.
- **Negative:** Slow peers may lose the close reason or an in-flight frame and observe an abnormal disconnect; retries and durable sync must handle transport loss. A 2-second bound needs operational observation.

## Alternatives considered

- **Wait indefinitely:** maximizes opportunity to deliver the code, but permits unbounded retained tasks and drain.
- **Use 5 seconds or longer:** gives slow links more time, but delays drain and retains displaced sockets longer.
- **Drop immediately:** minimizes retention but needlessly sacrifices close-code delivery to responsive peers.

## Revisit when

Measured close timeouts or mobile recovery failures show the bound is unsuitable, or drain and revocation semantics change.

## Related rules

- Related records: [ADR-017](ADR-017-websocket-authentication-and-session-revocation.md), [ADR-040](ADR-040-replaced-connection-close-code.md).
- [Decision governance](../governance/01_decision_governance.md) (`DEC-001`, `DEC-003`, `DEC-009`, `DEC-011`)
- [Backend](../governance/04_backend.md) (`BE-034`); [operations](../governance/11_operations.md) (`OPS-018`)
- [Protocol](../governance/05_protocol.md) (`PRO-019`, `PRO-033`); [client engine](../governance/06_client_engine.md) (`CE-013`); [security](../governance/09_security_privacy.md) (`SEC-001`, `SEC-011`)
