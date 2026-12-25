# ADR-064: Taste Data, Consent and Retention

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

Taste answers and chosen intent can reveal sensitive preferences. Both friends compare and introductions need an adult gate, clear consent and a way to leave.

## Decision

**Consent.** Before storing any answer, explain purpose, retention, sharing, random assignment in the trial, username disclosure on a match, leave and delete controls, and the temporary retention of an open introduction card after leaving. Record affirmative consent and policy version. Ask birth date neutrally on the device and calculate whether the person is at least 18 there; never transmit or store the date. Store only confirmed or refused and the decision date; only the operator can change a refusal. Friends compare shares answers after both finish; using them for introductions needs a separate affirmative choice. Never infer personality or use message text, replies or view timing.

**Data.** Store membership state, nickname, city, language, intent and at most three humour tags; card answer including skip and undo, optional tone only on a like, device revision and generation; pack state and answers; introduction and match state; up to three shared likes; and round algorithm version, seed, trial group and score where needed. Scores and groups never go to other users. Tone is for openers, never scoring. Do not derive a taste profile. Keep the common deck and rights records separate from personal data.

**Retention.** Keep membership and current introduction answers while opted in, subject to removal or reset. Packs expire after seven days; delete their answers 30 days after the pack closes or expires. Introductions close after six days. Keep only the pair history needed to prevent repeat introductions while both remain enrolled and match metadata while the match exists. Delete round seeds and aggregate bookkeeping when no longer operationally needed; set a fixed deadline before launch. Standard event, outbox and backup retention continues. Encrypt in transit and at rest and enforce access controls. Logs, traces, metrics, crash reports and push payloads contain no taste data, profiles, answers, scores, seeds, groups, pair IDs or consent details; use aggregate counts without identifiers.

**Leaving.** Pause prevents future matching but preserves data. On server confirmation, leave hides membership and stops new work. Every membership period, including join, rejoin and reset, gets a unique ID that is never reused. Answers, uploads, journal entries and replay name that ID; reject late uploads for old IDs, even after rejoining. Each device clears its answers and cached pictures when it learns of the leave. A bounded, idempotent job deletes personal profile, reactions, packs and answers, and personal round and score data; invalidate affected counterpart pack results and remove shared matching metadata as needed. For an open introduction, hide the leaving person’s side at once; the other person keeps its card with nickname and at most three shared likes until it closes, at most six days, when it is deleted. It cannot produce a match. Account deletion removes the card at once. Keep ordinary chats and independent blocks and ends. Account deletion invokes this workflow and ADR-062. Report completion separately from immediate hiding and retry failures. Backups persist for 35 days; restore replay uses ADR-062's journal pattern, removes only data for the named ID, and carries out a leave or reset whose outcome is unknown for that ID. Never infer ordering from restored numbers.

**Evidence.** Test consent and adult refusal on both tracks, no birth date transmission, separate consent, expiry, pause and leave, matching races, stale uploads after rejoin, shared-row deletion, leave followed by rejoin and another leave with a restore in between, restore replay and redaction.

## Not decided here

**Before launch:** set the deadline for completed round metadata and the deletion completion target. Before introductions, approve consent text and obtain legal advice on age assurance, intent and erasure. Memes stays switched off in every released build until its open decisions are resolved and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** People can understand sharing and leave without old devices recreating answers.
- **Negative:** Deletion may invalidate a counterpart's pack result; backups expire later.

## Alternatives considered

- **Store birth dates:** adds exposure beyond the adult check.
- **Permanent derived profiles:** introduces unsupported inference and more sensitive retention.

## Revisit when

Legal advice, processing purpose, age assurance or retention policy changes.

## Related rules

- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-034`, `SEC-037`)
- `docs/governance/11_operations.md` (`OPS-031`)
- ADR-022, ADR-062, ADR-063
