# ADR-072: Report a Person from a Chat
**Status:** Accepted (by the project owner, 2026-12-27)
**Date:** 2026-12-27
**Deciders:** Project owner

## Context
A person can be reported only from an introduction (ADR-069). In a chat one can only block. Anybody in a one-to-one chat may need to report the other person, whether or not they met through Memes. This is not part of v0.3.0.

## Decision
**A report always blocks.** A member of a one-to-one chat may report the other person for spam, harassment, underage, sexual, threat or other. One transaction stores the report and makes sure that the caller's block exists (ADR-063). While a report by the same person about the same chat is unhandled, a repeat stores no second report but still makes sure of the block, also when the person had been unblocked. After the report was handled, a new one can be made. A retry after a lost answer therefore adds nothing; only if the first report was handled in between does it make a second one, which does no harm.

**Deleting the account is no escape.** Somebody whose account is deleted or not verified can still be reported. The report is stored without a block, as with introductions. Its user ID points to the kept tombstone (ADR-062); no name is stored.

**Endpoint.** One authenticated endpoint takes the chat ID and the reason; the server finds the other person. An unknown chat and a non-member get the same `404`. The answer says only whether the caller has now blocked the person. It never shows that the other person has blocked the caller. The endpoint exists only while `RELAY_CONTACT_STOPS` is on. Locks follow the order of ADR-063 and never include device or session locks.

**No messages.** A report holds the two user IDs, the chat ID, the reason, the time and the time it was handled: no message text, picture or free text. `SEC-034` forbids server features, moderation included, that depend on message text.

**Storage.** One new table, added without changing `taste_reports`, whose introduction ID is required and which an older server still writes. At most one unhandled report exists per reporter and chat. Matching rounds leave out a pair with a chat report in either direction, as they do with introduction reports.

**Limits.** 10 reports per account in an hour and 30 in a day, repeats included, with the counters used today (ADR-049), so per server process; they must move to Redis before a second server process serves people. No number of reports punishes anybody automatically.

**Review.** Only the owner reads reports, with the existing `matching-reports` command. One list shows both kinds: underage and threat first, then the oldest. Handled reports are deleted after 90 days; unhandled ones stay. Account deletion keeps reports. Identifiers, reasons and outcomes never enter logs or public records.

**App.** The chat summary gains an optional `can_report`. When it is missing or false the app shows no row, so older servers and apps keep working. "Report this person" stands below Block in the chat menu and in Chat info, also when the person is already blocked or deleted. The steps are those of Memes, in shared parts. Before sending the app says: we get your reason and who is involved, not your messages; it also blocks; they are not told; in danger, call the emergency number. "Report sent" appears only after the server's answer, never because the chat already shows a block. It says that the person is blocked and how to unblock only when the answer says so; otherwise it says that the account no longer exists or cannot be blocked. It promises no personal answer.

**Rollout.** Every server process and the round command are updated before `can_report` is switched on. Small PRs, server and app apart: (1) table, list, clean-up and matching exclusion; (2) endpoint, limits and `can_report`; (3) engine and bridge; (4) shared report steps; (5) the chat rows.

**Before strangers use Relay.** Needed, but separate work: a way to suspend an account, a notice to the owner about new reports with a written reaction time, published rules and a contact address, a procedure for child abuse material and threats, and legal advice.

## Consequences
Every one-to-one chat has a way to report. Without messages many reports cannot be judged; the owner can only see who, why and when. The owner has to look at the list regularly.

## Alternatives considered
- **Attach the last messages:** easier to judge, but against `SEC-034`; needs its own decision.
- **Report without blocking:** leaves the reporter open to more contact.
- **Only chats from Memes:** leaves ordinary chats without a way to report.
- **Widen `taste_reports`:** changes a table an older server still writes.

## Revisit when
Legal advice, the number of reports, group chats or several server processes require it.

## Related rules
`DEC-001`, `DEC-011`, `BE-006`, `BE-041`, `BE-042`, `PRO-013`, `PRO-014`, `SEC-001`, `SEC-014`, `SEC-034`, `UID-036`, `TST-018`, `TST-020`, `TST-026`; ADR-049, ADR-062, ADR-063, ADR-069.
