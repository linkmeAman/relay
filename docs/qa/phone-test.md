# Phone test

Manual release check on two physical Android phones. Run it after the
automated gates pass and after installing the APK from the GitHub release
(ADR-033, REL rules). Every step has an expected result and a pass/fail box.
A failure at sign-up, sign-in, sending or receiving blocks the release.

Record a failure with the step number, what happened instead, a screenshot,
and the version shown in Settings.

## Before you start

- Two Android phones on the same network as the Relay server: **phone 1** and
  **phone 2**. Messaging always runs `<account A>` on phone 1 and
  `<account B>` on phone 2.
- Two accounts: `<account A>` (handle `<handle A>`, email `<email A>`) and
  `<account B>` (handle `<handle B>`, email `<email B>`). Give each a password
  of at least 10 characters. That password is the one chosen at verification.
  For registration use a different throwaway `<sign-up password A>` /
  `<sign-up password B>`, which must never sign in (ADR-051).
- Every section opens with a **State** line: which phone, which account, and
  whether it is signed in or out. Put both phones into that state before the
  first step. Where a section needs a different state, its text says which
  phone to switch and the section switches it back.
- The release APK and `SHA256SUMS.txt` from the public GitHub **Releases**
  page (ADR-038). The build has no default server; get the server address
  and the expected signer fingerprint from the owner over a separate trusted
  channel.
- The full HTTPS server URL from the owner (for example
  `https://<your-relay-server>`, an absolute `https://` origin with no path,
  query, or fragment). Release builds accept `https://` only and reject bare
  hostnames or `http://` addresses.
- Access to the inboxes used at sign-up, `<email A>` and `<email B>`. For a
  local server, use the test inbox on the machine that runs it.
- For local and agent runs, create and use accounts as described in
  [test-accounts.md](test-accounts.md) (roles, Mailpit codes, error codes
  and the two-failure stop rule).
- Placeholders used below: `<server address>`, `<account A>`, `<account B>`,
  `<handle A>`, `<handle B>`, `<email A>`, `<email B>`, `<unknown handle>`,
  `<masked email>`, `<version>`, `<device name>`.

## Update from the version before

Run this separately from the fresh install below, before sharing the new APK.
If anything is missing or a step fails, stop and record the failure; don't
uninstall the app or clear its data.

**State:** phone 1 has the published app of the version it updates from,
signed in as `<account A>`, with an existing chat with `<account B>`. Coming
from `v0.4.0` or later it also has Campfire progress. Phone 2 is signed in as
`<account B>`.

1. **Prepare offline:** on phone 1, open the chat and turn on airplane mode.
   If using `adb reverse`, remove it too (section 8). Send a distinctive
   message, type a different, unsent draft, then go back to Chats.
   - **Expected:** the message is waiting with a clock, and the draft remains
     when the chat is reopened.
   - **Result:** [ ] Pass [ ] Fail
2. **Install the update:** keep phone 1 offline and install the verified new
   APK over the existing app without uninstalling, for example with
   `adb install -r relay-v<version>-android.apk`. Open Relay.
   - **Expected:** the update installs and opens without asking for sign-in;
     Chats still shows the existing chat.
   - **Result:** [ ] Pass [ ] Fail
3. **Check local data:** open the chat on phone 1.
   - **Expected:** the existing messages, unsent draft and waiting message are
     still there; the waiting message still has a clock. Coming from `v0.4.0` or
     later, open Campfire, check that its progress remains and return to the
     chat.
   - **Result:** [ ] Pass [ ] Fail
4. **Send the waiting message:** turn airplane mode off and restore any
   `adb reverse`. Check the chat on both phones.
   - **Expected:** the waiting message changes to sent and appears exactly
     once on phone 2; the draft remains unsent on phone 1.
   - **Result:** [ ] Pass [ ] Fail
5. **Save a message:** on phone 1, long-press a sent text message and tap
   **Save**, then tap **Open** in the "Saved" confirmation.
   - **Expected:** **Saved messages** opens and shows that message.
   - **Result:** [ ] Pass [ ] Fail

## Play without an account

Run this separately on a fresh install of the verified APK, with no server
configured. Turn off the network.

1. Tap **Play without an account**, make a move and use **Hint**.
   - **Expected:** the puzzle and hint work without a connection or server.
   - **Result:** [ ] Pass [ ] Fail
2. Go Back, return to the puzzle, then close and restart the app and open it again.
   - **Expected:** Back returns to the first page and the progress remains.
   - **Result:** [ ] Pass [ ] Fail
3. Choose **Clear guest progress** in the puzzle menu and confirm.
   - **Expected:** guest progress is removed.
   - **Result:** [ ] Pass [ ] Fail
4. Make new guest progress, reconnect, configure the server and sign in with an
   account that hasn't played today's puzzle on this phone. Decline the save
   prompt, then save guest progress from the puzzle menu.
   - **Expected:** the progress is saved to the signed-in account on this phone;
     the guest copy remains.
   - **Result:** [ ] Pass [ ] Fail
5. Sign out and return to guest play.
   - **Expected:** guest progress remains playable after sign-out.
   - **Result:** [ ] Pass [ ] Fail

## 1. Install the APK from the GitHub release

**State:** phone 1 and phone 2 have no Relay install and no account.

1. **Download** `relay-v<version>-android.apk` and `SHA256SUMS.txt` into one
   folder.
   - **Expected:** both files are present and the release is marked as a
     pre-release.
   - **Result:** [ ] Pass [ ] Fail
2. **Verify** the download with `shasum -a 256 -c SHA256SUMS.txt`.
   - **Expected:** `relay-v<version>-android.apk: OK`.
   - **Result:** [ ] Pass [ ] Fail
3. **Install** on both phones with `adb install -r
   relay-v<version>-android.apk`, or open the file on each phone and allow
   installing from that app.
   - **Expected:** the app installs on both phones and the launcher
     shrink-wraps it as **Relay**.
   - **Result:** [ ] Pass [ ] Fail
4. **Cold start on a fresh install.** Launch the app on phone 1.
   - **Expected:** the native splash continues into the boot screen
     ("Getting things ready…" appears only if restoring takes more than
     1.5 s), then Welcome ("Pass it on."). A progress indicator may appear
     briefly while the app starts; it must never be followed by a white
     flash or an error. No white flash between them.
   - **Result:** [ ] Pass [ ] Fail
5. **Launcher icon.** Look at the home screen and the app drawer on both
   phones; on Android 13+ enable themed icons in the launcher settings.
   - **Expected:** the icon looks right in light and dark wallpapers, the
     themed icon uses the system palette, and the app name is **Relay**.
   - **Result:** [ ] Pass [ ] Fail

## 2. Startup error screen (v0.1.1+)

Startup must never crash and must never pretend there is "no server" when
something else broke (ADR-033). This screen is **not forcible by a tester**:
it appears only when startup itself fails (a bridge, secure-storage or engine
failure other than a missing or refused server address). Check it only if it
appears and mark this section **not applicable** if it never does; never
fake the failure by wiping app data.

1. **If startup fails:** launch the app until the failure happens.
   - **Expected:** no crash and no "no server" flow. The app shows the title
     "Relay couldn't start" (`startupErrorTitle`) over "Something went wrong
     while opening the app. Try again, and if it keeps happening, reinstall
     the app." (`startupErrorBody`) with a **Try again** button
     (`startupErrorRetry`).
   - **Result:** [ ] Pass [ ] Fail [ ] Not applicable
2. **Try again:** tap **Try again**.
   - **Expected:** the app retries startup and reaches the boot screen and
     Welcome once the failure is gone. It never loops, stays blank or
     crashes.
   - **Result:** [ ] Pass [ ] Fail [ ] Not applicable

## 3. Sign up with an email code (account A)

**State:** phone 1, `<account A>`, signed out and with no account yet. Phone
2 stays signed out until section 4. Sign-up runs on phone 1 only.

1. **Set the server** on Welcome: tap the server chip ("Set server" or
   "Server: <host>"), enter the full `https://` server URL (for example
   `https://<your-relay-server>`), tap **Save**.
   - **Expected:** snackbar "Server saved." and the chip shows the host.
   - **Result:** [ ] Pass [ ] Fail
2. **Start sign-up:** tap **Create account**.
   - **Expected:** step 1 "Pick your username", body "Friends find you by
     it. It can't be changed later.", helper "3–32 characters: letters,
     numbers and _", button **Next**.
   - **Result:** [ ] Pass [ ] Fail
3. **Pick a username:** enter `<handle A>` and tap **Next**.
   - **Expected:** step 2 "What's your email?", body "We'll send a 6-digit
     code to confirm it's you. Nobody else sees your email."
   - **Result:** [ ] Pass [ ] Fail
4. **Enter the email:** type `<email A>` and tap **Next**.
   - **Expected:** step 3 "Create a password", body "Use at least 10
     characters. A short sentence works great.", rule "At least 10
     characters" ticks once the password is long enough.
   - **Result:** [ ] Pass [ ] Fail
5. **Create the account:** enter `<sign-up password A>` and tap **Create
   account**.
   - **Expected:** the code step "Check your inbox", body "Enter the 6-digit
     code we sent to `<masked email>`.", a blank **Choose your password**
     field with a show/hide control, the button **Verify email and set
     password**, and a 60 s countdown "Resend code in 0:59" counting down.
   - **Result:** [ ] Pass [ ] Fail
6. **Wrong code:** type a wrong 6-digit code, enter `<account A>`'s password
   and tap **Verify email and set password**.
   - **Expected:** the code field shakes and clears, and the banner says
     "That code didn't work. Check it, or send a new one."
   - **Result:** [ ] Pass [ ] Fail
7. **Resend:** wait for the countdown to reach zero, then tap **Send a new code**.
   - **Expected:** snackbar "If that email needs a code, a new one is on its
     way." and the 60 s countdown restarts.
   - **Result:** [ ] Pass [ ] Fail
8. **Paste:** copy the code from `<email A>`, then tap **Paste**.
   - **Expected:** the 6 digits fill the field, focus moves to **Choose your
     password** and nothing is submitted. With no code on the clipboard, the
     snackbar says "No code found on the clipboard."
   - **Result:** [ ] Pass [ ] Fail
9. **Verify:** enter the correct code, check that typing its last digit does
   not submit, enter `<account A>`'s password and tap **Verify email and set
   password**.
   - **Expected:** "You're verified.", then an automatic sign-in to Chats.
     With no chats yet, the empty state reads "Welcome, @`<handle A>`!" over
     "Start a chat with a friend's username. Messages can wait to send while
     you're offline."
   - **Result:** [ ] Pass [ ] Fail

**State at the end:** phone 1 is signed in as `<account A>`; phone 2 is
signed out with no account.

## 4. Sign in

**State:** phone 1, `<account A>`, signed out (open You from Chats, tap
**Sign out** and confirm first). Phone 2, `<account B>`, signed out and with
no account yet.

1. **Open sign-in:** from Welcome, tap **I already have an account**.
   - **Expected:** "Welcome back" over "Sign in with your username.", with
     **Sign in**, "Forgot password?", "New here? Create account" and "Verify
     email".
   - **Result:** [ ] Pass [ ] Fail
2. **Wrong password:** enter `<handle A>` and `<sign-up password A>`, tap
   **Sign in**.
   - **Expected:** banner "Wrong username or password." The form stays usable.
   - **Result:** [ ] Pass [ ] Fail
3. **Correct password:** enter the right password and tap **Sign in**.
   - **Expected:** Chats opens with the chat list, or the empty state from
     step 3.9; no error banner.
   - **Result:** [ ] Pass [ ] Fail
4. **Sign up and sign in on phone 2:** sign up `<account B>` on phone 2
   (steps 3.1–3.9 with `<handle B>`/`<email B>`), then sign in with it.
   - **Expected:** phone 2 signs in to the same server as `<account B>`, and
     its Chats is empty or shows the same chats as the server.
   - **Result:** [ ] Pass [ ] Fail

**State at the end:** phone 1 signed in as `<account A>`; phone 2 signed in
as `<account B>`.

## 5. Reset the password

**State:** phone 1, `<account A>`, signed out (sign out from You first: the
reset starts on the Sign in screen). Phone 2 must be **signed out of
`<account B>` and signed in as `<account A>`** at step 1, so the reset is
seen on a device holding an A session; step 6 puts it back into B.

1. **Sign phone 2 into A:** on phone 2, sign out of `<account B>`, then sign
   in as `<account A>` (section 4, step 3).
   - **Expected:** phone 2 shows Chats for `<account A>`.
   - **Result:** [ ] Pass [ ] Fail
2. **Open reset:** on phone 1, on Sign in, tap **Forgot password?**.
   - **Expected:** "Reset your password", body "Enter your account's email.
     We'll send a 6-digit code.", button **Send code**.
   - **Result:** [ ] Pass [ ] Fail
3. **Request the code:** enter `<email A>` and tap **Send code**.
   - **Expected:** the reset screen "Enter your code", body "If an account
     uses `<masked email>`, we've sent it a 6-digit code." The same screen
     appears for an unknown email, with no hint that the account is missing.
   - **Result:** [ ] Pass [ ] Fail
4. **Set the password:** enter the code from `<email A>` and a new password
   of at least 10 characters, then tap **Set new password**.
   - **Expected:** "Password updated" over "Password updated. If you haven't
     verified your email, enter a verification code and choose your sign-in
     password to finish.", with **Sign in** and **Verify email** buttons.
   - **Result:** [ ] Pass [ ] Fail
5. **Old and new password:** on phone 1, sign in with the old password, then
   the new one.
   - **Expected:** the old password is rejected with "Wrong username or
     password."; the new password signs in. Phone 2, signed in as `<account
     A>` with the old session, leaves the chat and shows Welcome with the
     banner "This device was signed out. Sign in again to keep chatting."
     (same result as step 7.5).
   - **Result:** [ ] Pass [ ] Fail
6. **Restore phone 2:** sign phone 2 out of `<account A>` and back into
   `<account B>` (section 4).
   - **Expected:** phone 2 shows Chats for `<account B>`.
   - **Result:** [ ] Pass [ ] Fail

**State at the end:** phone 1 signed in as `<account A>` with the new
password; phone 2 signed in as `<account B>`.

## 6. Chat between two devices

**State:** phone 1 signed in as `<account A>`, phone 2 signed in as
`<account B>` (sign phone 2 back into B if section 5 left it elsewhere).
Messages between the accounts go `<account A>` → phone 1, `<account B>` →
phone 2.

1. **New chat:** on phone 1 tap the **New chat** button.
   - **Expected:** "New chat", search hint `friend_username`, body "Relay
     finds people by their exact username. Ask your friend for theirs."
   - **Result:** [ ] Pass [ ] Fail
2. **Unknown handle:** type a handle nobody owns.
   - **Expected:** "No one's using @`<unknown handle>`" over "Check the spelling, or
     ask your friend to sign up first."
   - **Result:** [ ] Pass [ ] Fail
3. **Your own handle:** type `<handle A>`.
   - **Expected:** "That's you!" over "Try a friend's username instead."
   - **Result:** [ ] Pass [ ] Fail
4. **Known handle:** type `<handle B>`.
   - **Expected:** a result row "@`<handle B>`" with "Tap to start
     chatting". Tapping opens the conversation and shows "Say hi to
     @`<handle B>`" over "Write a message to start the
     conversation."
   - **Result:** [ ] Pass [ ] Fail
5. **Back:** tap Back in the conversation.
   - **Expected:** returns to Chats, and the new chat is listed with "No
     messages yet".
   - **Result:** [ ] Pass [ ] Fail
6. **Send three quick messages:** type and send three short messages.
   - **Expected:** all three appear at once, grouped: the earlier bubbles
     share a tight corner and the last one has the rounded "baton" corner.
     Each starts with a clock, changes to one check when the server accepts
     it, and to two checks when phone 2 has received it.
   - **Result:** [ ] Pass [ ] Fail
7. **Receive on phone 2:** look at phone 2 while phone 1 is still open.
   - **Expected:** the Chats row shows an unread badge. Opening the chat
     shows the three messages in order and clears the badge.
   - **Result:** [ ] Pass [ ] Fail
8. **Reply from phone 2:** send a message back from `<account B>`.
   - **Expected:** phone 1 shows it in the open chat. With phone 1 on Chats,
     its row shows the unread badge and opening the chat clears it.
   - **Result:** [ ] Pass [ ] Fail
9. **Delivery states:** keep the chat open on phone 1 and go back to Chats on
   phone 2. Send a message from phone 1, then open the chat on phone 2.
   - **Expected:** on phone 1 the message shows one check (sent), then two
     checks (delivered) once phone 2 has received it, and two checks in a
     filled circle (read) only after phone 2 opened the chat. Failed sends
     show the error mark and "Not sent · Tap for options".
   - **Result:** [ ] Pass [ ] Fail
10. **Jump to latest:** on phone 1, exchange enough short messages with
    phone 2 to fill more than two screens. Scroll up more than one screen from
    the latest message, then stop scrolling and have phone 2 send two messages.
    - **Expected:** the place being read stays in view. The "Jump to latest"
      button appears and its badge shows the visible count "2"; tapping it
      scrolls down and clears the badge.
      With a single message the count reads "1" — the badge never says
      "new messages" in place of the number. The TalkBack label for the
      badge is checked separately in section 12.
    - **Result:** [ ] Pass [ ] Fail
11. **Message actions:** long-press a message, tap **Copy text**, then paste
    it somewhere.
    - **Expected:** snackbar "Copied." and the text is on the clipboard. A
      failed message offers "Try again" and "Delete"; **Delete** asks "Delete
      this message?" over "It was never sent, so only you can see it."
    - **Result:** [ ] Pass [ ] Fail

## 7. Devices list and sign-out

**State:** phone 1 signed in as `<account A>`. Phone 2 must be **signed out
of `<account B>` and signed in as `<account A>`** first: the devices list is
per account, so phone 2 only appears there while it holds an A session. Step
6 puts it back into B.

1. **Sign phone 2 into A:** on phone 2, sign out of `<account B>`, then sign
   in as `<account A>`.
   - **Expected:** phone 2 shows Chats for `<account A>`.
   - **Result:** [ ] Pass [ ] Fail
2. **Open You:** on phone 1, tap the avatar in the top bar.
   - **Expected:** the header shows "@`<handle A>`" and the account email,
     then rows "Devices" (subtitle "Where you're signed in"), "Settings"
     (subtitle "Server, about, licenses") and "Sign out".
   - **Result:** [ ] Pass [ ] Fail
3. **Devices:** tap **Devices**.
   - **Expected:** "Devices" over "You're signed in on 2 devices. Relay
     allows up to 5."; "This device" with "Active now"; "Other devices"
     listing phone 2 with "Last active <relative>".
   - **Result:** [ ] Pass [ ] Fail
4. **Revoke phone 2:** tap **Sign out** on phone 2's row, then confirm.
   - **Expected:** the dialog is "Sign out `<device name>`?" over "That device
     will be signed out right away and will need the password to sign back
     in."; confirming animates the row out and shows "<device name> signed
     out."
   - **Result:** [ ] Pass [ ] Fail
5. **Phone 2 notices:** bring phone 2 to the foreground, or wait a few
   seconds while it is connected.
   - **Expected:** phone 2 leaves the chat and shows Welcome with the banner
     "This device was signed out. Sign in again to keep chatting."
   - **Result:** [ ] Pass [ ] Fail
6. **Settings:** on phone 1, open You → Settings (still signed in as
   `<account A>`).
   - **Expected:** the **Server** section shows the server read-only with
     "Sign out to change the server."; **About** shows "Version `<version>`",
     "Open-source licenses" (a working screen), and **Technical details**,
     which expands to read-only User, Device and Session ids.
   - **Result:** [ ] Pass [ ] Fail
7. **Restore phone 2:** on phone 2, tap **I already have an account** and
   sign in as `<handle B>`.
   - **Expected:** phone 2 is back in Chats as `<account B>`.
   - **Result:** [ ] Pass [ ] Fail
8. **Sign out this device:** on phone 1, open You and tap **Sign out**, then
   confirm.
   - **Expected:** the dialog is "Sign out of this device?" over "You'll need
     your username and password to sign back in. Your chats stay on the
     server."; confirming returns to Welcome without the signed-out banner.
   - **Result:** [ ] Pass [ ] Fail

**State at the end:** phone 1 signed out of `<account A>`; phone 2 signed in
as `<account B>`.

## 8. Offline and reconnect

**State:** phone 1 signed in as `<account A>` (sign in first if section 7
signed it out); phone 2 signed in as `<account B>`. Open the A–B chat from
section 6 on phone 1.

When using `adb reverse` to reach the server, airplane mode alone does not
cut the connection. Remove the reverse as well to simulate offline, and
restore it when going back online.

1. **Send offline:** open a chat, turn on airplane mode, and send a message.
   - **Expected:** the bubble appears immediately with a clock. After about
     two seconds the banner "Waiting for network…" appears above the
     composer.
   - **Result:** [ ] Pass [ ] Fail
2. **Come back online:** turn airplane mode off.
   - **Expected:** the banner may show "Connecting…" or "Updating…", then
     disappears; the message's clock becomes one check, then two when phone 2
     has received it, and no duplicate is sent.
   - **Result:** [ ] Pass [ ] Fail
3. **Kill while pending:** with airplane mode on, send a message, then force
   stop the app; go online and reopen it.
   - **Expected:** the pending message survives the restart, is sent once,
     and reaches phone 2.
   - **Result:** [ ] Pass [ ] Fail
4. **Receive after an offline gap:** with phone 1 offline, send messages from
   phone 2, then bring phone 1 back.
   - **Expected:** the missing messages arrive once, in order, and the unread
     badge matches the number of new messages.
   - **Result:** [ ] Pass [ ] Fail

**State at the end:** phone 1 signed in as `<account A>`; phone 2 signed in
as `<account B>`.

## 9. Update-required

**State:** either phone, signed in or out — the blocking screen replaces
every route. This section needs a server whose wire protocol version is
newer than this build's: point the phone at it first and back to
the HTTPS server address afterwards.

This screen is only reachable when the server refuses this build's wire
protocol version: the server sends an `unsupported_version` error and closes
the connection with code 4003. With a matching server it cannot be triggered;
mark this section **not applicable** in that case instead of passing it.

1. **Trigger the refusal:** point the app at a server whose protocol version
   is newer than this build's, then sign in or open a chat.
   - **Expected:** every route is replaced by the blocking screen "Update
     required" over "This version of Relay can't talk to the server any more.
     Install the latest version to keep chatting."
   - **Result:** [ ] Pass [ ] Fail [ ] Not applicable
2. **No way past it:** press Back, then background and foreground the app.
   - **Expected:** the screen stays; there is no Back, no action button and no
     route out until the app is updated.
   - **Result:** [ ] Pass [ ] Fail [ ] Not applicable

## 10. Dark mode

**State:** phone 1 signed out of `<account A>` for step 1; sign in as
`<account A>` for step 2, and leave the theme alone between steps.

1. **Cold start in dark:** set the system to dark theme, force stop the app,
   and launch it.
   - **Expected:** the splash, boot screen and Welcome are dark with no white
     flash.
   - **Result:** [ ] Pass [ ] Fail
2. **Every screen:** with the system already dark, walk Welcome, the sign-up
   steps and the code step while signed out, then sign in as `<account A>`
   and switch between Chats, New chat, a conversation, You, Devices,
   Settings and Licenses.
   - **Expected:** the app follows the system theme without a restart;
     incoming and outgoing bubbles, banners, dialogs, the unread badge and the
     composer all stay legible.
   - **Result:** [ ] Pass [ ] Fail
3. **Back to light:** switch the system back to light.
   - **Expected:** the app follows immediately and no screen keeps dark colors.
   - **Result:** [ ] Pass [ ] Fail

## 11. 200% text

**State:** phone 1 signed out of `<account A>` for the sign-up repeat, then
signed in as `<account A>` for the chat and device steps.

1. **Set the largest text:** in Android Settings → Display, set **Font size**
   to the largest value and **Display size** to large (record the values you
   used).
   - **Expected:** every screen from Welcome through Settings reflows with no
     clipped labels, no overflow stripes and no unreachable buttons: Welcome
     and its server chip, sign-up steps and the code field, Chats, New chat, a
     conversation (header, bubbles, composer), You, Devices, Settings,
     Licenses and their dialogs.
   - **Result:** [ ] Pass [ ] Fail
2. **Repeat the main flows at that size:** sign up (section 3), send and
   receive (section 6, steps 4–6), and revoke a device (section 7, steps 1–4).
   - **Expected:** all the same results hold; nothing is cut off and every
     button remains tappable.
   - **Result:** [ ] Pass [ ] Fail
3. **Reset afterwards:** return Font size and Display size to their defaults.
   - **Expected:** the layout returns to normal.
   - **Result:** [ ] Pass [ ] Fail

## 12. Screen reader (TalkBack)

**State:** phone 1 signed out of `<account A>` for step 1; then signed in as
`<account A>` with phone 2 signed in as `<account B>` for steps 2–3.

1. **Welcome and auth:** turn TalkBack on and move through Welcome, the
   sign-up steps and the code field.
   - **Expected:** labels and controls are read sensibly. The code field
     announces "N of 6 digits entered" and never reads the digits themselves.
   - **Result:** [ ] Pass [ ] Fail
2. **Chats and a conversation:** move through a chat row and a message bubble,
   then have phone 2 send one message so the "Jump to latest" badge appears.
   - **Expected:** a chat row reads the handle, unread count, time and
     preview; a bubble reads its own text, sender and status ("Sending",
     "Sent", "Delivered", "Read", "Not sent"). The "Jump to latest" badge is
     announced as "1 new message" — the visible count alone (section 6, step
     10) is not enough. Tokens and session ids are never announced.
   - **Result:** [ ] Pass [ ] Fail
3. **Turn TalkBack off** when done.
   - **Expected:** no setting is left changed.
   - **Result:** [ ] Pass [ ] Fail

## Not covered

Push wake-up (content-free push notifications) is out of scope until push
ships in a later release; this run covers messaging, offline and reconnect,
and device revocation only.
