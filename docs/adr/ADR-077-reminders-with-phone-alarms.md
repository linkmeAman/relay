# ADR-077: Reminders with Alarms of the Phone

- **Status:** Accepted (owner, 2026-12-31)
- **Date:** 2026-12-31
- **Deciders:** project owner

## Context

Promises made in a chat scroll away. The owner asked for useful tools such as reminders. Relay can't send push notifications yet, but a phone can alert by itself. No messenger we found offers a reminder that both people have and either can finish.

## Decision

1. **Reminders belong to one person on one phone.** They are stored in the user's encrypted database (text, time, chat, done). A private reminder never leaves the phone; the text and the end of one for both are sent as ordinary messages, which the server can read like any message. At most 100 are open; finished ones are deleted after 30 days.
2. **For both.** A reminder for both people is a card (ADR-075). The other person adds it with a tap or not; nobody is told which. Finishing it queues a second card like any message, in the same database step; in a chat that this person blocked or ended nothing is sent. When that card reaches the other app, it marks the reminder as done there.
3. **Android's own alarm,** the kind that may come some minutes late (`setAndAllowWhileIdle`). No permission for exact alarms. The app says "around" and that it isn't for urgent things. Own small Kotlin code, no new package. iOS has no alerts in this version.
4. **Permissions:** `POST_NOTIFICATIONS`, explained and asked when the first reminder is set. ADR-041 keeps its own moment for messages; whichever comes first asks, and after a refusal neither asks again by itself. A reminder therefore asks on every server, also on one without push; this replaces only the sentence of ADR-041 that the app asks for no permission there. And `RECEIVE_BOOT_COMPLETED`, to set the alarms again after a restart. Without the first, the list works and says that it can't alert.
5. **Privacy.** The text goes to Android only with the alarm. A private file keeps only numbers and times for the restart; until Relay is opened again the alert then says "You have a reminder". The lock screen shows no text. Signing out removes all alarms. Nothing is logged. The file is a third exception to UID-033, next to those of ADR-073 and ADR-074, because the alarm runs without the engine; UID-033 is updated to say so.
6. **Place in the app.** A new feature folder `reminders` (UIA-002 gets this name), a tile on Chats, the + button in a chat and "Remind me" on a message.

## Consequences

- **Positive:** the first alerts Relay can give, offline and without a push service.
- **Negative:** some phones delay or stop alarms; a second phone of the same person doesn't know the reminder; a reminder that was finished by the other person can still alert until the app connects.

## Alternatives considered

- **Exact alarms:** punctual, but a special permission that Google Play allows only for clocks and calendars.
- **A notifications package:** saves some code, but brings far more than needed.
- **Reminders on the server:** same list on every phone, but the server would know more and could not alert without push.

## Revisit when

- Push notifications work (ADR-041).
- People ask for repeating reminders or the same list on two phones.

## Related rules

- `UIA-002`, `UID-009`, `UID-033`, `UID-037`, `UID-042`, `SEC-001`, ADR-041, ADR-063
