# Changelog

All notable changes are documented here in [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.

## [Unreleased]

## [0.4.2] - 2027-01-02

This small update corrects sign-in and chat behaviour. The app works with the v0.3.0, v0.4.0 and v0.4.1 servers. Only the server connection change below needs a server update. The file `relay-v0.4.2-android.apk` fits every supported phone; the smaller files are each for one processor type. If upgrading from v0.4.0 or earlier, read the earlier upgrade sections in `docs/release.md` too.

### Fixed
- A taken username no longer carries over when verifying a different email.
- Retrying automatic sign-in shows progress immediately and prevents repeated attempts.
- The local data reset warning now lists saved messages, reminders and this account's Campfire progress.
- Messages delayed by a connection limit are sent again after reconnecting.
- When reading older messages, new messages and loading older ones no longer move the place being read while the list is at rest. It can still move while scrolling.
- For people who run a server: a connection now closes after repeated refused frames instead of leaving later frames unanswered.

### Known limitations
- New messages do not send an alert; keep the app open and connected to receive them. Reminders can alert you without a connection, but Android can delay them, by 15 minutes or more when the phone lies unused. They need notifications to be allowed.
- After switching between Wi-Fi and mobile data, reconnecting can take a while. Reopening the app helps.
- Messages are not end-to-end encrypted: the person running the server could read them.
- The app doesn't tell you when a new version is out. Download it from the release page.
- Android only.
- For development testing only, on a server run by someone you know. Do not send sensitive information.
- When the app can't repair damaged saved chats by itself, you have to reset them by hand with "Reset local data on this device"; unsent text, messages that were not sent yet, saved messages, reminders and this account's Campfire progress are then lost. Guest progress stays.

## [0.4.1] - 2027-01-01

Update the app to play Campfire without an account. The app works with the v0.3.0 and v0.4.0 servers. If you run a server: only the sign-out fix below needs a server update. It changes the database and can't simply be undone, so read "Upgrade from v0.4.0 to v0.4.1" in `docs/release.md` first. The file `relay-v0.4.1-android.apk` fits every supported phone; the smaller files are each for one processor type.

### Added
- Play Campfire without an account: "Play without an account" on the first page opens today's puzzle. It needs no server and no connection. The progress stays on this phone, and anyone who uses the phone can see it; "Clear guest progress" in the puzzle's menu removes it. If it has something your account doesn't have yet, Relay asks once after you sign in or sign up whether to add it to your account on this phone. You can also do it later from the puzzle's menu.
- For people who run a server: scripts that fetch an encrypted copy of the server, every day if you set that up on a Mac, and restore it. The backup refuses to run while account deletion or Memes is switched on. Everything after the last copy is lost in a restore. The guide is `docs/runbooks/server-backup-restore.md`.

### Fixed
- When the connection drops for a moment while the app renews its sign-in, the app can try again and in many cases no longer signs you out. That works for five minutes after the server renewed the sign-in. This needs the server update.

### Known limitations
- New messages do not send an alert; keep the app open and connected to receive them. Reminders can alert you without a connection, but Android can delay them, by 15 minutes or more when the phone lies unused. They need notifications to be allowed.
- After switching between Wi-Fi and mobile data, reconnecting can take a while. Reopening the app helps.
- Messages are not end-to-end encrypted: the person running the server could read them.
- The app doesn't tell you when a new version is out. Download it from the release page.
- Android only.
- For development testing only, on a server run by someone you know. Do not send sensitive information.
- When the app can't repair damaged saved chats by itself, you have to reset them by hand with "Reset local data on this device"; unsent text, messages that were not sent yet, saved messages, reminders and this account's Campfire progress are then lost. Guest progress stays.

## [0.4.0] - 2027-01-01

Update the app; the v0.3.0 server and terminal client keep working without an update. An older version of the app can't open the chats on the phone afterwards. The file `relay-v0.4.0-android.apk` fits every supported phone; the smaller files are each for one processor type.

### Added
- Campfire: a daily puzzle with one of four kinds of night that can add a rule, hints and practice puzzles. It works offline and saves progress on this phone. You can share your time in a chat.
- Fireside question: one question a day in a chat behind "+". Each person sees the other’s answer after answering. Questions are in English.
- Reminders on Android: write down what to remember and when, with quick choices such as "In 1 hour". Relay alerts you around that time without a connection. Open the list at the top of Chats, mark a reminder as done, move it or delete it. The app asks for the permission to alert you only when you set your first reminder, and says why.
- Share a reminder in a chat: "+" beside the message box, then "New reminder" and "Both of us". The other person gets a card and decides whether to add it to their own reminders. When one of you is done, the other one sees it.
- "Remind me" on a message makes a reminder from its text, for you or for both of you.
- Save a message: hold it and tap "Save". You find it again under You > Saved messages, with search and a filter by person, or in the info of its chat, and a tap opens the chat at that message. Saved messages are only on this phone and the other person doesn't see what you save. You can keep up to 500; signing out removes them.
- Older apps and the terminal client show reminders, Campfire and fireside question cards as normal messages with one technical line at the end; the answer is readable there.

### Fixed
- Tapping a button twice quickly no longer opens the same page twice. Message bars with a button now disappear after eight seconds, or wait when a screen reader is in use.

### Known limitations
- New messages do not send an alert; keep the app open and connected to receive them. Reminders can alert you without a connection, but Android can delay them, by 15 minutes or more when the phone lies unused. They need notifications to be allowed.
- After switching between Wi-Fi and mobile data, reconnecting can take a while. Reopening the app helps.
- Messages are not end-to-end encrypted: the person running the server could read them.
- The app doesn't tell you when a new version is out. Download it from the release page.
- Android only.
- For development testing only, on a server run by someone you know. Do not send sensitive information.
- When the app can't repair damaged saved chats by itself, you have to reset them by hand with "Reset local data on this device"; unsent text and messages that were not sent yet are then lost.

## [0.3.0] - 2026-12-28

Update the server first, then the app and the terminal client. An older version of the app can't open the chats on the phone afterwards. The file `relay-v0.3.0-android.apk` fits every supported phone; the smaller files are each for one processor type.

### Added
- Block a person from the three-dot button of a chat or from chat info. You then can't message each other, the chat stays, and they are not told. Settings > Privacy > Blocked people lists the people you blocked, and you can unblock them there. This needs a server that offers blocking.
- Choose how Relay looks under Settings > Look: Fresh (light), Sunset (dark) or Pop (dark). Relay uses Fresh until you choose another one. The choice is saved on this phone only, and Relay no longer follows the phone's dark mode.
- Report a person from the three-dot button of a chat or from chat info. The person running your server gets the reason and who is involved, not your messages. Reporting also blocks the person if their account can be blocked; the app tells you whether it did. They are not told. While your report about a chat is still open, reporting that chat again doesn't change the reason you gave. This needs a server that offers blocking.
- Text you typed but did not send stays in its chat after you close the app or restart the phone. The chat list shows it as "Draft:". Relay keeps text up to the last completed save and tells you if a save fails.
- Tap the picture or the name at the top of a chat to see who it is with, when it started, and to copy the username. The three-dot button offers the same.
- Without a connection, "You" shows your saved username and email, with a note and Retry.
- Settings > Account > Delete account removes your account after you enter your password again. Messages you sent are hidden but stay on the server, and copies on other devices can't be recalled. It is for testing, only on a private server whose owner switched it on and is its only user; restoring an older backup there brings the account back. A chat with a deleted account shows "Deleted user".

### Changed
- Sign-in, chats, You, settings and devices have a new design.
- The sign-in screen has one entry, "Verify email", for people who still have to confirm their email. It replaces "Enter email code".
- Signing out warns that unsent text on this phone is removed, and asks first when your local data can't be opened.
- Signing up, confirming an email and resetting a password now answer in steps of half a second.
- For the person running the server: this version changes the database, and once people can block each other you cannot go back to the older server. Make a backup, run `relay-server migrate` before you start the new version, and follow the steps in `docs/release.md`. Build the server and the terminal client from the tag `v0.3.0`. Nobody is told about new reports: `relay-server matching-reports` lists the open ones, so look regularly.

### Fixed
- If Relay can't tell whether a message was sent, the chat says so and offers "Try again". That never sends the message twice.
- A chat you scrolled up in keeps its place when new messages arrive while another page is open on top of it.
- Signing out finishes even when the app gets no answer or the phone's storage hangs, and the app warns you if saved sign-in details can't be removed.
- The keyboard stays open when an error under a field appears or goes away while you type.
- The sign-in, sign-up, code and password screens are easier to use on small phones, in landscape and with large text. The Tab key and "next" follow the fields and buttons.
- The app asks the keyboard not to correct passwords, usernames, email addresses and server addresses, and on Android 8 or newer asks it not to learn passwords.
- If you sign out or change the account while the app is still preparing to send a message, the app no longer tries to send it afterwards.

### Known limitations
- No push notifications; keep the app open and connected to receive messages.
- After switching between Wi-Fi and mobile data, reconnecting can take a while. Reopening the app helps.
- Messages are not end-to-end encrypted: the person running the server could read them.
- The app doesn't tell you when a new version is out. Download it from the release page.
- Android only.
- For development testing only, on a server run by someone you know. Do not send sensitive information.
- When the app can't repair damaged saved chats by itself, you have to reset them by hand with "Reset local data on this device"; unsent text and messages that were not sent yet are then lost.

## [0.2.0] - 2026-12-24

Update everything: the server, the app and the terminal client. Older versions do not work correctly with this one. If you use the app, install this version when the person running your server tells you to, and do not sign up or confirm an email code before the server is updated.

### Added
- Ticks on your own messages in a chat: one check means sent, two checks mean delivered, and two checks in a filled circle mean read. They are always on.
- "Reset local data on this device": offered when the chats saved on the phone are damaged or can't be read. Messages that were not sent yet are lost; the others are downloaded from the server again.
- Without a connection, the app now opens with the chats saved on the phone.
- The server limits how often someone can try to sign in or sign up. At the limit the app says "Too many attempts. Wait a moment and try again."
- The server limits how fast messages can be sent. The app keeps the extra messages and sends them by itself a little later; the terminal client says how long to wait.
- Terminal client: `relay history` shows sent, delivered or read for your own messages, and `relay read` marks a chat as read up to a message.
- For the person running the server: operating figures at `/metrics` on a separate internal address. Set `RELAY_METRICS_ADDR` (for example `127.0.0.1:9090`) on every deployed server and never make that address public. `/readyz` reports whether the server can reach its database.

### Changed
- Sign-up: your username is claimed, and the password you sign in with is set, when you confirm the code from the email. If someone else took the username meanwhile, you can choose another one with the same code.
- If you signed up but never confirmed your email, signing in now says "Wrong username or password." Tap "Enter email code" on the sign-in screen, enter a code and choose your password.
- Terminal client: `relay verify` now asks for the password you want to sign in with, and passwords are hidden while you type them.
- Terminal client: `relay send` no longer runs while `relay listen` is running with the same profile; use a second profile (`RELAY_CONFIG_DIR`). `relay history` has a new last column with the message status.
- When the same device connects a second time, the older connection stops, but the device stays signed in. The app then offers to reconnect.
- Relay's data is no longer part of Android backup or a transfer to a new phone. Sign in on the new phone to load your chats from the server.
- For the person running the server: this version changes the database, and you cannot go back to the older server afterwards. Build the server and the terminal client from the tag `v0.2.0`. Stop the server, update every app and terminal client, then update the server. The steps, with one server version in between, are in `docs/release.md`; read them before you start.

### Fixed
- Once the app is open, saved chats show at once instead of waiting for a network request that is still running.
- Connecting to the server now has a time limit of 15 seconds, so a stalled attempt is given up and tried again.
- Missed messages arrive sooner: the server now also checks for them every 15 seconds while you are connected.
- The app reconnects when you leave it with Back and open it again.
- If the server repeatedly rejects the app's sign-in, or repeatedly makes it load all chats again, the app stops and shows "Can't connect – Retry" instead of trying without end. You stay signed in.
- The saved chats and the key that opens them stay together: if the phone can't read the key, the app shows an error you can retry instead of replacing the key or signing you out.

### Known limitations
- No push notifications; keep the app open and connected to receive messages.
- After switching between Wi-Fi and mobile data, reconnecting can take a while. Reopening the app helps.
- Android only.
- For development testing only, on a server run by someone you know. Do not send sensitive information.
- When the app can't repair damaged saved chats by itself, you have to reset them by hand with "Reset local data on this device".

## [0.1.1] - 2026-12-11

### Added
- One-to-one chats, exact username lookup, message sync and encrypted local storage.
- Email verification and password recovery using six-digit codes, with resend.
- Refreshed Android interface, dark mode, settings and device management.
- HTTPS-only signed Android builds with a configurable server and safe startup.

### Fixed
- Startup retry errors, server switching hangs and message resend after reconnect.
- Release signer verification and first-open encrypted storage initialization.

### Known limitations
- No push notifications; keep the app open and connected to receive messages.
- Reconnection after going offline or changing networks can stall (ADR-036 proposed).
- Android backup may restore an unusable encrypted database key or secure storage.
- v0.1.0 was tagged, but its release was never published.
