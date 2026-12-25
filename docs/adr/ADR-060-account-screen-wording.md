# ADR-060: Account Screens Say "Username" and Offer One "Verify Email" Entry

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner
- **Supersedes:** ADR-050 and ADR-051, only in the wording clauses listed below

## Context

ADR-050 and ADR-051 quote texts for the mobile app. Two parts of that wording no longer fit:

- The quoted texts say "handle", while the fields, titles and other texts of the app say "username". People see two words for one thing.
- ADR-050 names two sign-in labels, "Enter email code" and "Send a new code". Both open the same page, so sign-in shows two buttons that look like different actions.

The texts are part of accepted Decisions, so changing them needs a new record (DEC-012). The rules behind them are not in question.

## Decision

**The mobile app's account screens say "username", and sign-in has one "Verify email" entry. Only wording and the number of buttons change.**

### "Username" in shown texts

Every text the mobile app shows says "username" where ADR-050 or ADR-051 says "handle". The meaning stays the same. The exact texts replaced are:

| Quoted in ADR-051, "Bounds and client behavior" | Replacement |
|---|---|
| "Your handle is secured only after verification." | "Your username is secured only after verification." |
| "That handle is taken. Choose another; your password will be set when verification succeeds." | "That username is taken. Choose another; your password will be set when verification succeeds." |

The first replacement also applies where the sentence is part of a longer text, such as the dialog for verifying later.

"Handle" stays the technical name. API fields, error codes such as `handle_taken`, database columns, code and localization key names do not change. The command-line client keeps its texts and its `--handle` option.

### One entry on sign-in

Sign-in always shows one entry, "Verify email", before any sign-in attempt and after every answer. It opens the verification page, which asks for the email and has both the code field and the action to send a code. This replaces the labels "Enter email code" and "Send a new code" on sign-in. The button shown after a password reset opens the same page and has the same words.

"Send a new code" stays next to the wrong-code error, as ADR-031 requires.

### Clauses amended

| Record / clause | Replaced here | Retained |
|---|---|---|
| ADR-050, "Identity and observable behavior", paragraph "Clients always offer…" | For the mobile app: the two quoted sign-in labels; the word "handle" in the explanation that it is secured only after verification | Recovery is always offered, independent of login's response; the email is asked for locally; that explanation is still shown; account state is never inferred or requested to decide whether to offer recovery |
| ADR-051, "Bounds and client behavior" | The two quoted texts in the table above | Every other text, field, action and rule there, including "Sign-in always offers code entry/resend independently of login outcome", which the single entry meets, and the offer of verification to everyone after a reset |

Everything else in ADR-050 and ADR-051 stays in force, as already amended by ADR-051 and ADR-058. No endpoint, request, response, limit, stored data or verification step changes.

Widget tests must show that sign-in offers exactly one "Verify email" entry before an attempt and after different failures, and that it opens the page with the code field and the send action. A test over the app's text file (`app_en.arb`) must show that no shown text says "handle". Changes that depend on this record are not merged until it is Accepted. On acceptance, the status lines of ADR-050 and ADR-051 link here; their Decision text stays unchanged.

## Consequences

- **Positive:** People see one word for their username and one clear way to verify their email. Sign-in has one button less.
- **Negative:** The app's words and the technical name differ, so contributors must know that "username" on screen is `handle` in code and in the command-line client. Resending a code is named only on the page behind the entry, not on sign-in itself. Readers of ADR-050 and ADR-051 must follow the link for the current wording.

## Alternatives considered

- **Follow ADR-050 and ADR-051 literally:** needs no new record and no change, but keeps two words for one thing and two buttons for one page.
- **Keep two buttons, change only the word:** names resending directly on sign-in, which helps someone whose code has expired. Not chosen because both buttons open the same page, and that page shows both actions at once.
- **Say "handle" everywhere in the app:** matches the technical name, but would change many texts to a less familiar word.
- **Rename `handle` in the API and code as well:** gives one word everywhere, but breaks existing clients for a wording problem.

## Revisit when

Users fail to find how to get a new code from sign-in, the verification page no longer shows both actions, or Relay adds a second name for a person, such as a display name.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`–`DEC-004`, `DEC-010`–`DEC-012`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-014`, `UID-041`), `docs/governance/09_security_privacy.md` (`SEC-003`)
- ADR-031, ADR-050, ADR-051, ADR-058
