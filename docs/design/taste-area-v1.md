This specification belongs to ADR-066 and ADR-067; the ADRs win.

# Taste area starting values

These starting values may change by a reviewed pull request.

- Limit each image to 300 KB and the encrypted cache to 40 MB; bound download time.
- While the first page, the cards or the introduction of a member is in sight and the app is in front, the introduction is read again every 15 seconds. After failures in a row the wait doubles, up to 2 minutes. Nothing is read under another place of the bar, a chat, a sheet or a dialog, or while a reply or a report runs. A failure changes nothing on the page; a refusal has the access read again. An answer waits while a finger is on the page or the page slides. A screen reader says once that somebody was found.
- Put the bar at the bottom edge at full width when text is above 130%, the window is lower than 640 dp, or it is narrower than 340 dp.

## Pages

The drawings of 2026-12-27 show the character; this list says what each page does (ADR-073, ADR-066). Colours come from the theme roles only, and pictures keep their own.

- **First page, not joined:** a hero with the headline, the three steps with one line each about what happens, and "See how it works" fixed at the bottom.
- **First page, member:** the three steps ("Sort memes", "We look", "Meet") with the present one marked, and a block that says where the person is. From 130% text on, where the steps stand below each other, they come last. The Memes settings are behind the gear. Below the block:
  - *Sorting:* one main button to the cards, and a card with the next meme and how many are left.
  - *We look:* nothing has to be done, so there is no main button. The block says that somebody appears here, that it can take a while and that it is not promised. A card "While you wait" gives the reason for more answers, with an outlined button.
  - *Somebody found:* a block in the colour for people (the role of the You area) with "New", initials, nickname, up to three shared memes and the main button "Meet …" inside it; from 130% text on the button comes before the memes. Below is only a quiet row to more memes.
  - *Answered:* the own answer with the nickname, what it leads to, and an outlined button to see the person again. Nothing hints at the other answer.
  - *Both said yes:* both by name, and the main button "Open the chat".
  - *Paused or introductions off:* no steps, only why nothing happens. A row leads to an introduction that is still open.
- **Joining:** "Step n of 3" with a bar. The consent text is approved word for word. The birth date can be typed or chosen in the calendar, which has a button of its own and never points at an age limit.
- **Cards:** the title is always "Sort memes", with the place in the deck ("13 of 40") small at the end of the app bar where there is room. One strip states the goal in words ("12 more, then we look for somebody", or "You have enough answers. More make it easier to find somebody.") with the bar underneath; for people who are paused or have introductions off, it keeps their honest words. The hint, the word chips (in one horizontal row that scrolls sideways if needed) and the notes keep their place so nothing jumps when a card is answered. Below the card stand two equal pill buttons side by side (stacked if the words don't fit beside each other): "Not for me" on the left and "I like it" on the right, with icon and word inside. Under them is one quiet row with "Undo" at the start and "Skip" at the end; where the page is low, sideways, or has large words, "Undo" and "Skip" stay in the app bar. After the answer that reaches 20 (once per visit, not when paused), the page shows what happens next in place of the cards with "Back to Memes" and "Sort more memes" (or "Done sorting" and Memes settings when introductions are off, without saying we look if somebody was already found or matched). After the last card the page says what comes next only to somebody who can be introduced now.
- **Introduction:** the nickname as the title, then a block with initials, nickname and how long it is open, up to three shared memes, and one card that says what an answer leads to, in sight without scrolling on 360x640. "Not now" and "Interested" stand side by side in a fixed place, equal and outlined before an answer; the chosen one is filled and has a tick. An answer never moves or resizes them: only when the words don't fit with the tick are they below each other from the start, "Interested" first. Under them stands that the answer can change until it closes; from 130% text on, this and how long it is open come after the card. Reporting has a row that explains it and a flag in the app bar, which is in sight on a small phone. A tap on a shared or liked meme shows it larger, with its description.
- **Report:** a tap marks a reason, "Continue" leads on, and the confirmation repeats the reason before anything is sent. The page afterwards says first whom to call in danger, then what happens next and how to unblock.
- **Your taste:** likes among all answers as words and as a bar, the words with their counts, and the liked memes in two columns (one above 130% text), each with "Take back".
- **Memes settings:** the profile, two switches (introductions, pause) and leaving. While paused, a banner offers "Resume".
