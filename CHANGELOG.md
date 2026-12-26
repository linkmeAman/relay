# Changelog

All notable changes are documented here in [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.

## [Unreleased]

### Added
- Settings > Account > Delete account removes your account from the server after you enter your password again. For now only on a server whose owner switched it on for testing.
- A chat with a deleted account shows "Deleted user".
- Chat info: tap the picture or the name at the top of a chat to see who it is with, when the chat started, and to copy the username. The new three-dot button in a chat offers the same. For chats from before this update, the day appears once the app has reached the server.
- The chat list shows "Draft:" and your unsent text for a chat where you typed something and did not send it. "Not sent" and unread messages are shown first. The chat keeps its place in the list.
- Block a person from the three-dot button of a chat or from chat info. You then can't message each other, the chat stays, and they are not told. "Unblock" is in the same places and at the bottom of the chat; the text you had typed is still there. This needs a server that offers blocking.
- Settings > Privacy > Blocked people shows everyone you blocked, and you can unblock them there.

### Changed
- Signing up, confirming an email and resetting a password now answer in steps of half a second.
- This version changes how chats are saved on the phone. An older version of the app can't open them afterwards.
- The sign-in screen has one entry, "Verify email", for people who still have to confirm their email. It replaces "Enter email code".
- Without a connection, "You" now shows your username and email saved on the phone, with a note and Retry, instead of only an error.
- Text you typed but did not send stays in its chat, also after you close the app or restart the phone. Relay saves it on this phone while you type and keeps it up to the last completed save; if a save fails, the chat says so. Sending or deleting it, signing out and resetting the local data remove it.
- If Relay can't tell whether a message was sent, the chat says so and offers "Try again". That never sends the message twice.
- Signing out from the page that says your local data couldn't be opened now asks first. Every sign-out question, and the one for resetting local data, says that unsent text on this phone is removed.

### Fixed
- The app stays usable when the phone's storage hangs while you sign out.
- The keyboard stays open when an error under a field appears or goes away while you type.
- The app now warns you if removing sign-in details from this phone takes too long, and tries to remove them before stopping a stalled session.
- Signing out no longer gets stuck when the app gets no answer, and old sign-in data is cleared even if the next sign-in fails.
- On very short windows, the main button scrolls with the form so its full touch target remains reachable.
- On small phones, with large text and in landscape, the field you type in no longer hides behind the button at the bottom or the keyboard on the sign-in, sign-up, code and password screens. Its error text shows too, as far as the screen has room. Where the button has no room over the keyboard, as in landscape, it comes back when the keyboard closes.
- On the same screens, the Tab key goes through the fields first and then the buttons at the bottom. At sign-up, "next" on the keyboard goes to the next step, also in landscape.
- The app asks the keyboard not to correct passwords, usernames, email addresses and server addresses, and on Android 8 or newer asks it not to learn passwords. Before, the keyboard could change a password while it was shown with the eye button.
- If you sign out or change the account while the app is still preparing to send a message, the app no longer tries to send it afterwards.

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
