# 14 — Chat screens (feature `chat`)

## 0. Data and application changes this feature needs (after P0)

- **`ChatRepository` additions** (data layer, behind the `ChatBridgeApi` seam):
  - `Future<ConversationSummary?> conversation(String id)`, from bridge `chat_conversation`
  - `Stream<ConversationSummary?> watchConversation(String id)`: the same stored row now, and again after a `conversations` change or a resync. Changes that arrive during a read lead to one more read, so the last state always comes. It reads this phone only and never asks the server. It does not follow `messages` and `pending` changes, so its preview can be behind. A first read that fails is an error. It ends the stream, unless a change arrived meanwhile: then one more read follows, and a chat replaces the error. A later read that fails changes nothing, and the next change reads again.
  - `Future<void> markRead(String conversationId, int upToSequence)`, from bridge `chat_mark_read`
  - `Stream<String?> watchMyHandle()`. It emits `account_me_cached()` first, then calls `account_me()` to refresh, and re-reads the cache on each `me` change event (ADR-031 engine persistence). There's no Dart-side cache (UIA-028). Exposed through `myHandleProvider` (a `StreamProvider.autoDispose`).
  - `Future<void> discard(String conversationId, String clientMessageId)`, from bridge `chat_discard` (failed sends only)
  - `Future<UserLookupResult> lookup(String handle)`, returning `found(handle)`, `self`, `notFound` or a failure. It wraps `account_lookup` plus the existing `isSelf`.
  - `Stream<ConnectionPhase> watchConnection()`, replacing `watchConnected()`. Map the `ChatSyncState.state` values: `live` → live, `connecting` → connecting, `catching_up` → updating, `reset_required` → serverUpdateNeeded (ADR-029; waits for a server update), `replaced` → replaced (ADR-040; close `4012`, manual reconnect), `offline` / `signed_out` → offline, `connection_failed` → connectionFailed (ADR-042), `update_required` → updateRequired (P0 §F; it drives the router flag, and the banner ignores it). Keep `watchConnected()` as a deprecated wrapper (`phase == live`) until P8, then remove it if unused.
- **Banner mappings:** `ConnectionPhase` → `ChatConnection` → `RelayConnectionPhase` preserves live, connecting, updating, offline, serverUpdateNeeded, replaced and connectionFailed. Unknown bridge states keep the last known phase. `serverUpdateNeeded` uses `dns_rounded` and `connectionServerUpdateNeeded`; `replaced` uses `sync_disabled_rounded` and `connectionReplaced`, with `connectionReconnect` hint and the same reconnect action below, retaining credentials/pending sends.
- **Connection-failed retry (Chats and Conversation):** `ChatConnectionBanner` maps `ConnectionPhase.connectionFailed` through `ChatConnection.connectionFailed` to `RelayConnectionPhase.connectionFailed`. After 2 s not live, show "Can't connect – Retry" (`connectionFailed`) with `sync_problem_rounded`; the whole strip is a 48 dp button with hint "Retry" (`connectionRetry`). Its `onAction` calls the connection controller's `reconnect()` → repository `reconnect()` → `chatReconnect`. ADR-042 stops automatic recovery after three qualifying post-refresh authentication failures; manual retry or a real lifecycle resume starts a fresh count. Keep credentials and pending sends, with no sign-out, redirect or modal (`design/12` §5, UID-023).
- **`ConversationSummary` / `ConversationItem` gain:**
  - `lastMessagePreview` (now actually mapped)
  - `previewKind` (`none | self | peer | parked`)
  - `previewState` (`none | pending | failed | sent`)
  - `unreadCount` (now real)
  - `startedAt` (UTC, or null while this phone has not learned it): when the server created the chat, from `ChatSummary.created_at`. Missing text, text that is no time and a time without a zone all count as unknown. It is never filled with another time, such as now or the last activity.
  - `draftPreview` (ADR-061): the unsent text of this chat, cut like `lastMessagePreview`, or null. The engine gives it only when the row shows it, so the app never compares it with anything.
  - `lastReadSequence` (int, from the ADR-032 summary). Map it in `bridge_chat_repository.dart` and add it to the test fakes and builders.
- **`MessageItem` gains `sequence`** (nullable for pending messages). Pending timestamps parse correctly once P0 is in.
- **Pending events (ADR-032):** a `pending` change for conversation X refreshes the chat list **and** X's message stream. A `pending` change with no id refreshes all of them. Today's code ignores pending events for the list and requires an id for messages; fix both, with stream tests.
- **`timeline_builder.dart`** (application layer, a pure function with unit tests) turns `List<MessageItem>` (newest first) plus `lastReadAtOpen` (the summary's `last_read_sequence`, **captured once when the screen opens**) into `List<TimelineEntry>`, where `TimelineEntry` is `bubble(item, position) | dateChip(day) | unreadDivider`.
  - **Group rule:** consecutive messages from the same sender, under 5 minutes apart, on the same local day. Date chips and the unread divider always break a group.
  - It runs in the provider, never in `build()` (UID-029).
- **Narrow rebuilds:** rows and bubbles use `ref.watch(provider.select(...))` (UID-030, UIA-023).

## 1. ChatsScreen (`/chats`): home

```
┌──────────────────────────────┐
│ Chats                   (AS) │  RelayAppBar: title Chats; action RelayAvatarButton(me) → You
├──────────────────────────────┤
│ ⟳ Connecting…                │  RelayConnectionBanner (only when not live > 2 s)
├──────────────────────────────┤
│ (AS) @asha            14:02  │  RelayChatRow (unread: bold + `primary` time + badge)
│      You: see you there ✓  ② │
│ (RK) @rohan        Yesterday │
│      Haha that's perfect     │
│ (MI) @mira               Mon │
│      ⚠ Not sent              │
│                              │
│                [✎ New chat ] │  RelayFab extended; collapses to icon on scroll down
└──────────────────────────────┘
```

- **Rows:** `RelayChatRow` in a `ListView.builder` with `lg` side padding, grouped in one card of `RelayCardSlice`s (`surfaceContainerLow`, `cardBorder` edge, `lg` corners at the first and last row, inset dividers), in engine order (latest activity first). The scroll padding leaves the last row clear of the FAB. At large text the time and the badge stand below the preview (`design/11` §5).
  - Tap → `pushNamed(conversation, {conversationId})`.
  - Long-press → selection haptic, then a `RelaySheet` titled "@handle" with one row, "Copy username" (snackbar "Username copied."). Nothing else in v2.
- **Preview text by kind:**

  | Kind | Shown |
  |---|---|
  | `self` | "You: " + preview, plus a status icon (pending / sent / failed) |
  | `peer` | the preview |
  | `parked` | italic `messageRemoved` "Message deleted" |
  | `none` | `chatRowNoMessages` "No messages yet" |
  | failed | `chatRowNotSent` "Not sent" with an error icon (replaces the preview) |
  | draft | `uiDraft` "Draft:" and the unsent text, no status icon (replaces the preview) |

- **Which line (ADR-061), first match wins:** the newest item is a failed send → "Not sent"; anything unread → the preview; unsent text → "Draft:"; otherwise the preview. The engine decides this in one place (`relay-storage`, the chat overview) and compares no times. The order and the time of the rows do not change. The list reads again when a chat with unsent text is left, after a send and after reading, not because of saves while typing.

- **Time:** `relayTimestampLabel(lastActivityAt)`.
- **Semantics:** `chatRowSemantics` (ICU):
  ```
  "{handle}, {unread, plural, =0{} =1{1 unread message, } other{{unread} unread messages, }}{time}, {preview}"
  ```
- **States (UID-017):**
  - **loading:** `RelayLoadingView(label: chatsLoading "Loading your chats")`, matching the existing test label.
  - **empty:** `RelayEmptyView(illustration: emptyChats)`. The FAB is **hidden** in this state, so there is one hero.
    - Title: `chatsEmptyTitleNamed` "Welcome, @{handle}!" when `myHandle` is known, otherwise `chatsEmptyTitle` "No chats yet".
    - Body: `chatsEmptyBody` "Start a chat with a friend's username. Messages can wait to send while you're offline."
    - Action: `RelayButton(primary, large, icon: add_comment_rounded, label: actionStartChat "Start a chat")`.
  - **error:** `RelayErrorView(message: mapped)`, with retry only when retryable. A `storage` error adds `RelayButton.text` "Sign out". It first asks with the same dialog as You (`design/15` §1), then calls the injected `onSignOut`. The dialogs for signing out and for resetting the local data always end with "Unsent text on this phone is removed."
  - **data:** the list.
- **FAB:** `RelayFab(label: actionNewChat "New chat", icon: add_comment_rounded)`. Listen to the scroll direction: down collapses it, up extends it.
- **Back:** Android back exits the app; this is the root.
- **Tests:**
  - All four states.
  - Preview kinds, including failed, parked and draft.
  - Unread styling plus the badge and its semantics.
  - The connection banner threshold and `connection_failed` mapping, label, 48 dp retry button semantics and `chatReconnect` action.
  - The avatar opens You.
  - The FAB is hidden when empty, then collapses and extends on scroll.
  - The long-press copy sheet.
  - 200% text.

## 2. NewChatScreen (`/chats/new`)

```
┌──────────────────────────────┐
│ ←  New chat                  │
│ ( 🔍 @ friend_username   ✕ ) │  RelaySearchField, autofocus, prefix "@"
│ Relay finds people by their  │  helper (idle only)
│ exact username.              │
│ ┌──────────────────────────┐ │
│ │ (AS) @asha               │ │  result row (RelayChatRow, preview "Tap to start chatting")
│ │      Tap to start chatting│ │
│ └──────────────────────────┘ │
└──────────────────────────────┘
```

| State | Trigger | UI |
|---|---|---|
| idle | the field is empty | `newChatHelp` "Relay finds people by their exact username. Ask your friend for theirs." |
| invalid | the text is not empty and fails the handle regex (after 400 ms with no typing) | inline field error `validationHandleInvalid` |
| searching | valid input, 400 ms debounce, lookup in flight | `RelayLoadingView.compact(label: newChatSearching "Looking for @{handle}…")` |
| found | lookup ok and not self | one result row in a card like the chats (avatar, "@handle", `newChatTapToStart` "Tap to start chatting"). Tap or keyboard submit → `openDirect`. The row shows busy, then `pushReplacementNamed(conversation)`. |
| self | your own handle | `RelayEmptyView(noResult, 96)`: `newChatSelfTitle` "That's you!" / `newChatSelfBody` "Try a friend's username instead." |
| not found | 404 | `RelayEmptyView(noResult)`: `newChatNotFoundTitle` "No one's using @{handle}" / `newChatNotFoundBody` "Check the spelling, or ask your friend to sign up first." |
| error | network / internal | `RelayBanner(error, mapped, actionLabel "Retry")` |

- Below the search state, the signed-in username is shown when known, with a copy action that reads the current account when tapped.
- Each keystroke cancels the in-flight lookup by ignoring stale results (track the latest query id in the controller).
- `openDirect` errors: `invalid_request` (self) → the self state; `not_found` → the not-found state; others → banner.
- **Tests:**
  - The debounce (fake async).
  - Each state.
  - Stale results are ignored.
  - Open success replaces the route.
  - The self state uses the ported old lookup tests (ground rules §5).

## 3. ConversationScreen (`/conversations/:conversationId`)

```
┌──────────────────────────────┐
│ ← (AS) @asha ›             ⋮ │  RelayAppBar: leading back; one button (avatar 40, "@asha", chevron); options
├──────────────────────────────┤
│ ⟳ Waiting for network…       │  RelayConnectionBanner (>2 s)
├──────────────────────────────┤
│          ( Today )           │  RelayDateChip
│ ╭────────────╮               │
│ │ hey! you   │               │  incoming first   (baton corner bottom-left on last)
│ │ around?    │               │
│ ╰────────────╯ 14:01         │
│ ─────── New messages ─────── │  RelayUnreadDivider (only at open)
│               ╭───────────╮  │
│               │ yes! 5 min│  │  outgoing last → baton corner bottom-right
│               │   14:02 ✓ │  │
│               ╰──────────╯   │
│                          (↓2)│  jump-to-latest (when scrolled up), badge = new while away
├──────────────────────────────┤
│ ( Message…            ) (➤)  │  composer: RelayTextField multiline 1–6 lines + RelayIconButton.filled
└──────────────────────────────┘
```

### 3.1 Header
- `ChatRepository.watchConversation(id)` provides `peerHandle` and follows the stored summary while the chat is open. So the header, the options and Chat info (§3.6) change together. This fixes the "@Chats" bug, and the router no longer needs to pass the handle.
- **Header button** (`ChatHeader`): avatar, name and a 20 dp chevron are one button, at least 48 dp high, that opens Chat info (§3.6). A long name is shortened. Screen readers hear one node, `chatInfoForName` "Chat info for {name}". The empty bar next to it does nothing.
- **Deleted person (ADR-062):** list, header and Chat info show `deletedUser` "Deleted user" and a neutral avatar, never the stored handle. The row has no long-press, the options offer only Chat info and, when the server allows it, "Report this person" (§3.7); Chat info has no other action either. `deletedCannotMessage` "You can't message this user." stands in place of the message box, as for a blocked person, once the box has nothing left to save.
- **Options** (`ChatOptionsButton`): `more_vert_rounded`, tooltip `moreChatOptions` "More chat options". It opens a `RelaySheet` titled `chatOptionsTitle` "Chat options" with "Chat info" (`chatInfoTitle`), "Copy username" (`actionCopyUsername`), Block or Unblock (ADR-063) and "Report this person" (§3.7), in this order. Only options that work are listed; none is greyed out.
- While the name loads, the title is empty. If the chat is not found or can't be read, the title is "Chat" (`conversationFallbackTitle`); a storage failure shows at once. In all three cases there is neither a header button nor an options button: they would lead to an empty page. Both appear as soon as the phone stores the chat.
- After an account change the old name is never shown, also when the new one can't be read.
- Back uses `canPop ? pop : goNamed(chats)` (`design/12` §4).

### 3.2 Timeline
- A `ListView.builder(reverse: true)` (UID-027) over `TimelineEntry`.
- Bubbles use `RelayMessageBubble(position: …)`, aligned toward the end for self and the start for the peer, with `lg` side padding. Their colours use the bubble roles; failed messages have an `error` border as well as the retry line. Incoming bubbles show **no** sender label, since it's 1:1 and the header says who. The unread marker is a labelled line.
- Time label: `relayClockLabel(sentAt)`, using the server time for confirmed messages (UID-015).
- **Unread divider:** anchored to a **sequence boundary**, not a count. When the screen opens, capture `lastReadAtOpen = summary.lastReadSequence`. The divider is shown **only once the loaded history reaches the boundary**, meaning at least one loaded message has `sequence ≤ lastReadAtOpen`. It then sits directly above the peer message with the smallest `sequence > lastReadAtOpen`. Because the boundary is already loaded, later pages and new messages can't move it. If `lastReadAtOpen == 0` (everything is new) or the boundary isn't loaded yet, show no divider. It disappears when the screen is reopened. Unit-test incoming messages after open, and pagination after open.
- **Load older:**
  - When the list is within 600 px of its top (`extentAfter`, since the list is reversed), call `chatActions.loadOlder(id)` once per in-flight request.
  - Show a compact 24 dp spinner as the last list item while loading.
  - The reverse list keeps the scroll position when items are added.
- **Mark read (ADR-032):** while the newest entry is within the viewport (scroll offset under 48 px), call `markRead(id, newestConfirmedSequence)`. Debounce it by 300 ms. Call again when new peer messages arrive while at the bottom, and when the app resumes. A call that fails stored nothing: send it again after the same 300 ms, at most three times until the next of these events, and never for an account that has ended.
- **Covered chat:** while another page lies over the chat, it starts no new read mark.
  - It counts as covered from the push until that page has really gone. A cancelled back gesture uncovers nothing. Sheets, dialogs and menus don't cover it (`design/12` §4).
  - On cover: the timer stops, the highest visible message is forgotten, and scroll and measuring reports are ignored. A mark the engine already has may finish.
  - After the page has gone, and when the app comes to the front: wait for a frame, read the scroll position, measure what is visible, and only then mark again.
  - Two copies of one chat share one controller. Only the uncovered copy reports; a covered or closed one never stops it.
  - When the account changes, marking stops at once and starts again from nothing.
  - When the user has scrolled up and messages arrive under the page, the message that was being read is at the same height after coming back, unless the user takes the list before that is done.
- **Jump to latest:**
  - Shown when the scroll offset exceeds one viewport height.
  - A 48 dp `RelayIconButton(tonal, arrow_downward_rounded, tooltip "Jump to latest")` with a `RelayBadge` counting peer messages that arrived while scrolled up.
  - Tap → animate to 0 over `medium`, or jump instantly when farther than 3 viewports or under reduced motion.
- **New outgoing bubble:** wrapped in `RelayEnter` (rise and fade, `short`). Sending while scrolled up jumps to the bottom.
- **Long-press on a bubble** (selection haptic) opens a `RelaySheet` with these rows:
  - "Copy text" (`actionCopyText`, absent for parked messages) → clipboard, then snackbar "Copied."
  - For own failed messages: "Try again" (`actionRetry`) → `composer.retry(clientMessageId)`, and "Delete" (`actionDeleteMessage`, error color) → `RelayDialog.confirm(title: deleteFailedTitle "Delete this message?", body: deleteFailedBody "It was never sent, so only you can see it.", confirm "Delete", destructive)` → `discard(...)` (UID-020).
  - Tapping a failed bubble opens the same sheet.
- **States:**
  - **loading:** `RelayLoadingView.compact` centered.
  - **empty:** `RelayEmptyView(handoff, 96)`. Title `conversationEmptyTitle` "Say hi to @{handle}". Body `conversationEmptyBody` "Write a message to start the conversation." The composer stays visible and focusable.
  - **error:** `RelayErrorView` with retry when retryable.
  - **data.**

### 3.3 Composer (`chat/presentation/widgets/composer.dart`)
- **Bar:** `surfaceContainer` background, `sm` vertical / `md` horizontal padding, `SafeArea(top: false)`.
- **Field:** `RelayTextField(hint: composerHint "Message", minLines: 1, maxLines: 6, keyboard: multiline, textCapitalization: sentences, textInputAction: newline)`. The field label is visually hidden but present for semantics: "Message".
- **Send:** `RelayIconButton(filled, send_rounded, tooltip: actionSend "Send")`. Enabled only when `text.trim().isNotEmpty` and the UTF-8 length is at most 8192 bytes.
- **Over 7,000 bytes:** show the helper `composerBytesLeft` "{count, plural, =1{1 byte left} other{{count} bytes left}}". Over 8192: an error "That message is too long." with Send disabled.
- **On send:**
  1. Light haptic.
  2. Take `submitted = controller.text`, then call `composer.send(submitted)`, which returns a sealed `SendResult`. The text goes to the engine as typed; only the engine trims it.
  3. On success, remove the submitted text only while it is still untouched at the start of the field; text typed after it stays. Once the user has changed or deleted that part during the send, leave the field alone, even if they typed the same words again.
  4. On failure, keep the text and show a snackbar with the mapped error.
  5. Tests: a repository failure keeps the text; an edit while sending survives; success clears it.
- **Unsent text:**
  - `ComposerController` is the only owner of a chat's unsent text (ADR-061): it reads, saves and sends it, one command at a time. `ComposerState` holds the text and the text being sent, outside the screen, one per conversation. The field's controller stays in the widget (UID-034).
  - Text survives leaving the chat, closing the app and restarting the phone, up to the last completed save. Text with only whitespace is not kept.
  - **Reading:** until the stored text is there, the field takes no typing (`readOnly`) and looks as always. Then the text is there with the cursor at the end.
  - **Saving** (`DraftSaveTimes`, start values to be measured): about 1 second after the last key, about every 3 seconds while typing goes on, and at once on leaving the chat, when something covers it, on going to the background and on emptying the field. Nothing is saved when nothing changed. A save shows nothing and builds nothing again. The chat list hears only of the save on leaving.
  - **The line under the field** has a 16 dp `warning_rounded` icon, is a live region and keeps its place while its button runs:

    | Situation | Text | The field |
    |---|---|---|
    | the stored text can't be read | `composerDraftUnreadable` "Your unsent text could not be loaded." + `actionTryAgain` "Try again" | takes no typing |
    | the result of a send is unknown | `composerSendUnanswered` "Relay can't tell yet whether this was sent." + "Try again" | takes no typing |
    | a save failed | `composerDraftNotSaved` "Not saved on this phone yet. If Relay closes now, this text is lost." | as always |
    | over 64 KiB | `composerDraftTooLong` "Too long to be kept. If Relay closes, this text is lost." | as always |

    "Not saved" goes when a save has worked. The next try comes with the next change, on leaving and on going to the background. The text stays in memory until then.
  - **Result of a send unknown:** "Try again" repeats the same text with the same id (ADR-006). Nothing is saved before it has an answer. Text typed during the send stays in the field and is saved after that.
  - With large text over the keyboard, the bar scrolls when it needs more room than the chat has.
  - A send goes on when the chat is closed. Success removes the submitted text there; a failure keeps it. If the chat is open again when the send fails, its screen shows the usual snackbar, once. The snackbar shows only while this chat is in front. If something lies over the open chat, the snackbar waits until that has closed. If the chat is closing or closed, there is no message, then or later; the text is simply still there on return. Until the send has ended, Send stays off for this chat, also after coming back.
  - It is stored only in the engine's encrypted database and is never logged (SEC-001).
  - It ends with its account: any sign-out, a forced one too, a change of account and a confirmed reset of the local data remove it, even if the same user signs in again.

### 3.4 Status display (UID-019/020)
- Own confirmed messages show `sent` (one check). `pending` shows a clock. Non-retryable failures show `failed`, with the failed bubble style and the "Not sent · Tap for options" line.
- Outgoing messages show `delivered` and `read` when the server confirms the corresponding peer receipt; otherwise they show `sent`.
- The semantics labels use the existing ARB keys "Sending", "Sent", "Delivered", "Read" and "Not sent".

### 3.5 Tests
- The header uses the looked-up handle.
- Grouping and positions (unit-test `timeline_builder`: same sender within 5 min, a day break, the divider break).
- Date chips and the unread divider placement.
- Load-older triggers once and shows the spinner.
- markRead is called with the newest sequence, debounced, and not called when scrolled up.
- A covered chat marks nothing, and what is seen after coming back is marked once: pages opened directly, closed, replaced, removed or dragged, with and without movement, and across a router refresh, the background and an account change.
- Jump-to-latest visibility and badge.
- Send clears the field only after a successful result, and only the submitted text. Failure keeps the text; an edit during a send survives.
- Failed-message Delete shows a confirmation and calls `discard`.
- The header button and the options: 48 dp, spoken labels, one page on a double tap, keyboard, right-to-left, a 32-letter name at 200% text, none for an unknown chat.
- The way to Chat info and back: text and cursor, reading place, running and failing sends.
- Unsent text: leave and return, a send that ends after leaving, a failure with the chat open again, while it is closing and while it is covered, deleting and typing again during a send, two chats, text with only whitespace, and every way the account can end. Also a new app side, slow and failing reads and saves, the save times, every answer to a send, and the app ended around a save and a send.
- The byte limit.
- Long-press: copy, and retry on failed.
- The connection banner, including the `connectionFailed` threshold, retry button semantics/action and retained session.
- Bubble semantics.
- 200% text with no overflow.
- Reduced motion: no enter animation.

### 3.6 Chat info (`ChatInfoScreen`, `/conversations/:conversationId/info`)

```
┌──────────────────────────────┐
│ ← Chat info                  │  RelayAppBar
├──────────────────────────────┤
│            ( AS )            │  RelayAvatar hero 96, not spoken
│            @asha             │  titleLarge, a heading, wraps and is never shortened
│  Chat started on May 3, 2026 │  bodyMedium, onSurfaceVariant; missing when unknown
│ ┌──────────────────────────┐ │
│ │ ⧉ Copy username          │ │  RelaySection with one RelaySettingsRow
│ └──────────────────────────┘ │
└──────────────────────────────┘
```

- `RelayScaffold(width: list)`; the avatar, name and known date sit in a Chats-coloured `RelayHero`. `xl` above the avatar, `lg` to the name, `xs` to the date, `xl` to the row. Order on the screen and for screen readers: name, date, copy, then one section with Block or Unblock and "Report this person" (§3.7).
- It shows only what this phone holds and sends no request. It has no connection strip; the "credentials not saved" banner does appear. It follows the stored summary while it is open: the date appears, a name changes and an unavailable chat becomes available without leaving the page. After an account change it starts again from loading. The "New messages" divider does not follow; it keeps the read position from opening (§3.2).
- **Chat started on** (`chatStartedOn` "Chat started on {date}"): the day the server created the chat, with `relayFullDateLabel`: day, month and year in the language and time zone of the phone, also for a chat opened today. It is worked out again when the app comes to the front, because the time zone can have changed. Unknown means that the row is missing, without a gap and without a word about it. After an update from a version that did not keep the date, it comes with the next refresh of the chat list.
- **Copy username** copies the name without the `@`, as New chat accepts it. The name is the one the signed-in account holds when the row is tapped, here and in the chat options (§3.1); if there is none then, the copy counts as failed. The snackbar comes after the phone has answered: `usernameCopied` "Username copied." or `usernameCopyFailed` "Couldn't copy username." The row menu on Chats (§1) uses the same function.
- **States (UID-017):**
  - **loading:** `RelayLoadingView(chatInfoLoading "Loading chat info…")`.
  - **error:** `RelayErrorView(chatInfoLoadFailed "Couldn't load chat info.")`, with Retry only when retryable.
  - **unknown chat:** `RelayEmptyView(noResult, chatInfoUnknownTitle "Chat unavailable.", chatInfoUnknownBody "This chat isn't available on this device.")`.
  - **data.**
- **Tests:** every state, the exact texts, the date (known, unknown, today, arriving while the page is open, another time zone), following the stored chat, copy and refused copy, 360×640 at 200% text with a 32-letter name, reading order, right-to-left, sign-out, account change and update required on the page.

### 3.7 Report this person (ADR-072)

- **Row** (`ReportPersonRow`): `flag_rounded`, `tasteReport` "Report this person" with `chatReportHelp` "Tell us what is wrong. It also blocks this person.", in `error`. It stands directly below Block or Unblock, in the chat options and in Chat info, only while the stored chat says `can_report`. It is also there when the person is blocked, or alone when the account is deleted. An older server doesn't say it, and then there is no row.
- **Shared words:** the reasons and the texts that are the same in Memes use the same ARB keys (`taste…`).
- **Step 1, the reason:** `RelayReportSheet` "Why do you report this person?" with "Choose a reason. Nothing is sent yet.", the six reasons, "Continue" and "Cancel". There is no field for own words.
- **Step 2, what it does:** a second sheet "Report and block this person?" with "Reason: …", `chatReportExplain` "We get your reason and who is involved, not your messages. It also blocks this person: you can't write to each other. They are not told." and "In danger? Call your local emergency number." Only its button "Report and block", below all of that, sends. Cancel, Back and a tap beside it send nothing.
- **While it is sent** the button shows progress and takes no tap; Cancel, Back and a tap beside the sheet do nothing. A drag never closes this sheet, because it could not be held back.
- **No success:** the sheet stays with its reason, says why in a `RelayBanner.error`, and the button says "Try again":

  | What happened | Text |
  |---|---|
  | no connection, or no usable answer | `chatReportUnclear` "We don't know if your report arrived. Check your connection and try again." A second report does no harm. |
  | too many reports | `chatReportTooMany` "You sent many reports in a short time. This one was not sent. Try again later." |
  | the session has ended | `errorSessionEnded` |
  | anything else | `chatReportRefused` "Your report was not sent. Try again." |
  | the server doesn't know the chat any more | `chatReportChatGone` "The server no longer knows this chat. Your report was not sent.", with only "Close" |

- **Report sent** (`ReportSentScreen`, `/conversations/:conversationId/reported`) comes only after the server's answer. That the chat shows a block is no answer. "Back to Chats" leads to Chats, the arrow to where the report began.
  - Blocked: `chatReportBlocked` "This person is blocked: you can't write to each other. They are not told.", the emergency line first, then "We look at your report." and how to unblock.
  - Not blocked: `chatReportNotBlocked` "This person is not blocked: the account no longer exists or can't be blocked. They are not told.", without the line about unblocking.
  - It promises no personal answer.
- **The chat** shows the block through the stored summary, as after a block; nothing else says so.
- **Account:** a report belongs to the account that opened the reasons (`ChatReporter`). After a sign-out or another sign-in nothing is sent and no answer shows. If only the chat was left while the report was sent, a snackbar tells the end.
- The reason, the person and the chat are never logged (SEC-001).
- **Tests:** the row in every contact state, every reason, both answers, every failure and trying again, double taps, closing each step, a block that arrives first, the chat left meanwhile, sign-out with another account at each step, a link to the page, 320 dp at 200% text, and what screen readers hear.

### Blocked people

The paginated list has an explanation above the rows, which make one card like the chats (`RelayCardSlice`). Each full name wraps; the unblock button moves below it on narrow screens and at larger text sizes. No block date is shown because the model has none.
