# ADR-069: Memes for Named Testers Before Release

- **Status:** Accepted (by the project owner, 2026-12-26)
- **Date:** 2026-12-26
- **Deciders:** project owner
- **Affects:** ADR-066 and ADR-067 (the not-available page, for people who have taste data); ADR-064 (what its legal advice before introductions means for the owner's own accounts)

## Context

ADR-062 to ADR-067 keep Memes switched off in every released build until its open decisions are resolved and G7/G8 allow it. ADR-033 (decision D1, option A) and ADR-038 allow development testing with at most five named people on the owner's own server. They do not say whether such a test may include Memes. The owner wants to try it early, and only with people they allow.

## Decision

**A separate test app.** Memes may be switched on before G7 only in a test build that is not a release: it has its own application ID and name, so it installs beside Relay. The owner gives it to each tester directly. It is never a GitHub Release asset, a public workflow artifact or a store upload. This is development testing under ADR-033, D1, with all its conditions: the owner's own development server, HTTPS only, and at most five named people besides the owner, not five more. Every released build keeps the build switch off.

**Only people the owner allows.** The server decides, not the app. `RELAY_MATCHING` alone admits nobody. Two more settings name the allowed accounts by user ID: `RELAY_MATCHING_OWN_ACCOUNTS` for accounts the owner alone uses, and `RELAY_MATCHING_TESTERS` for the other people. Together they are the list. Both are empty by default, and an empty list admits nobody. The owner approves every person and account on it: at most five other adults with one account each. The server and the command that runs a round do not start if a setting is malformed, names more than five testers, names an account twice, or if the list has more than ten accounts. Logs, metrics and error messages never contain the list or its IDs.

**What the list controls.** For an account that is not on the list, the authenticated status shows Memes as off, and matching routes answer `403 matching_unavailable`, except leaving, deletion of taste data and reporting. The list is checked for both people when a round is stored and, under ADR-065's eligibility barrier, before an introduction is made or opens a chat. Leaving, deletion of taste data and reporting are never blocked by the list, on the server or in the app: for somebody who has taste data, the not-available page of ADR-066 also offers these three, and nothing else of Memes. This replaces ADR-066 and ADR-067 only for that page. `RELAY_MATCHING` off still switches off every matching route except status (ADR-065); to stop matching while somebody has taste data, the owner empties the list and leaves the switch on. Chats and blocking do not depend on the list.

**Changing the list.** All serving instances and the command that runs a round are stopped, and started with the new list before matching runs again, so that two lists never work together.

**Before the first other person.** The owner first tests alone, with accounts only they use. Before anybody else is listed, these work on the server they will use and are tested on a phone:

- one block for all chats (ADR-063), enforced by every serving instance;
- account deletion (ADR-062);
- adult gate, consent, pause and leaving with deletion of taste data (ADR-064), with the consent text approved by the owner;
- reporting an introduction, with reports the owner reads, and limits on every matching route;
- only pictures that meet ADR-066: owned, commissioned or checked CC0, without faces;
- the list itself: automated tests show that an unlisted, a removed and a listed account get the right answer on every matching route, in a round and at an introduction, and that a round takes no tester's account until the advice and the code change named below.

The owner knows each tester to be an adult and tells them that it is a test, what is stored and how to leave. ADR-064 still requires legal advice before introductions: until then nobody is introduced to another person. Until then the server enforces this: a round takes only accounts from `RELAY_MATCHING_OWN_ACCOUNTS`, whoever else is listed. An introduction between two of these accounts reaches only the owner, so it is a test and not an introduction in the sense of ADR-064. Rounds with other testers need the advice, a record of it in `docs/gates/G2.md` and a code change approved by the owner.

**Records.** The repository is public. The owner records in `docs/gates/G2.md` the date, the number of testers and that the conditions above are met, never names, accounts, the server address or test results.

**End.** The permission ends when the owner ends it, or at G7, whichever comes first. The list is then emptied on every serving instance, and the switch stays on until no taste data is left. Everyone is asked whether they want to continue under the rules that apply then; without a yes, their taste data is deleted as in ADR-064.

## Not decided here

Opening Memes to more people, G7 and G8 themselves, attachments (DEC-026), notifications for Memes, and the open decisions of ADR-064 to ADR-066 that concern a release.

## Consequences

- **Positive:** The owner can learn from a few trusted people early. Neither a leaked test app nor the matching switch alone admits an account that is not on the list.
- **Negative:** A second application ID must be built and signed. Testers can sort cards but meet nobody before the legal advice. Changing the list needs a restart of the server. Five people cannot prove that the matching works well, only that it works.

## Alternatives considered

- **Wait for G7:** safest, but the first outside experience would come after most of the work.
- **Limit access only by sharing the server address, as ADR-038 does:** every account on that server could then join matching.
- **Invitation codes inside the app:** more code and one more secret to leak, for at most five people.

## Revisit when

More than five testers are wanted, G7 is reached, or the server is shared with people who are not testers and need their own Memes setting.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-026`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-014`)
- `docs/governance/12_release_gates.md` (`REL-001`)
- ADR-033, ADR-038, ADR-062, ADR-063, ADR-064, ADR-065, ADR-066, ADR-067
