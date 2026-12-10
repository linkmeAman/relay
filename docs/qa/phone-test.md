# Phone test

Manual release check on two physical Android phones. Run it after the
automated gates pass and after installing the APK from the GitHub release
(ADR-033, REL rules). Every step has an expected result and a pass/fail box.
A failure at sign-up, sign-in, sending or receiving blocks the release.

Record a failure with the step number, what happened instead, a screenshot,
and the version shown in Settings.

## Before you start

- Two Android phones on the same network as the Relay server; phone A and
  phone B use two different accounts.
- The release APK and `SHA256SUMS.txt` from the private **Releases** page.
- The server address, for example `https://<server address>`. Release builds
  accept `https://` only.
- Access to the email inbox used at sign-up. For a local server, the test
  inbox is Mailpit at `http://127.0.0.1:8025` on the machine that runs it.
- Placeholders used below: `<server address>`, `<handle>`, `<email>`,
  `<masked email>`, `<version>`, `<device name>`.

## 1. Install the APK from the GitHub release

1. **Download** `relay-v<version>-android.apk` and `SHA256SUMS.txt` into one
   folder.
   - **Expected:** both files are present and the release is marked as a
     pre-release.
   - **Result:** [ ] Pass [ ] Fail
2. **Verify** the download with `shasum -a 256 -c SHA256SUMS.txt`.
   - **Expected:** `relay-v<version>-android.apk: OK`.
   - **Result:** [ ] Pass [ ] Fail
3. **Install** with `adb install -r relay-v<version>-android.apk`, or open the
   file on the phone and allow installing from that app.
   - **Expected:** the app installs and the launcher shrink-wraps it as
     **Relay**.
   - **Result:** [ ] Pass [ ] Fail
4. **Cold start on a fresh install.** Launch the app.
   - **Expected:** the native splash continues into the boot screen
     ("Getting things ready…" appears only if restoring takes more than
     1.5 s), then Welcome ("Pass it on."). No white flash between them.
   - **Result:** [ ] Pass [ ] Fail
5. **Launcher icon.** Look at the home screen and the app drawer; on
   Android 13+ enable themed icons in the launcher settings.
   - **Expected:** the icon looks right in light and dark wallpapers, the
     themed icon uses the system palette, and the app name is **Relay**.
   - **Result:** [ ] Pass [ ] Fail

## 2. Sign up with an email code

1. **Set the server** on Welcome: tap the server chip ("Set server" or
   "Server: <host>"), enter `https://<server address>`, tap **Save**.
   - **Expected:** snackbar "Server saved." and the chip shows the host.
   - **Result:** [ ] Pass [ ] Fail
2. **Start sign-up:** tap **Create account**.
   - **Expected:** step 1 "Pick your username", body "Friends find you by
     it. It can't be changed later.", helper "3–32 characters: letters,
     numbers and _", button **Next**.
   - **Result:** [ ] Pass [ ] Fail
3. **Pick a username:** enter `<handle>` and tap **Next**.
   - **Expected:** step 2 "What's your email?", body "We'll send a 6-digit
     code to confirm it's you. Nobody else sees your email."
   - **Result:** [ ] Pass [ ] Fail
4. **Enter the email:** type `<email>` and tap **Next**.
   - **Expected:** step 3 "Create a password", body "Use at least 10
     characters. A short sentence works great.", rule "At least 10
     characters" ticks once the password is long enough.
   - **Result:** [ ] Pass [ ] Fail
5. **Create the account:** enter a password of at least 10 characters and tap
   **Create account**.
   - **Expected:** the code step "Check your inbox", body "Enter the 6-digit
     code we sent to `<masked email>`.", and a 60 s countdown "Resend code in
     0:59" counting down.
   - **Result:** [ ] Pass [ ] Fail
6. **Wrong code:** type a wrong 6-digit code and tap **Verify**.
   - **Expected:** the code field shakes and clears, and the banner says
     "That code didn't work. Check it, or send a new one."
   - **Result:** [ ] Pass [ ] Fail
7. **Resend:** wait for the countdown to reach zero, then tap **Resend code**.
   - **Expected:** snackbar "If that email needs a code, a new one is on its
     way." and the 60 s countdown restarts.
   - **Result:** [ ] Pass [ ] Fail
8. **Paste:** copy the code from the email, then tap **Paste**.
   - **Expected:** the 6 digits fill the field. With no code on the
     clipboard, the snackbar says "No code found on the clipboard."
   - **Result:** [ ] Pass [ ] Fail
9. **Verify:** enter the correct code and tap **Verify**.
   - **Expected:** "You're verified.", then an automatic sign-in to Chats.
     With no chats yet, the empty state reads "Welcome, @`<handle>`!" over
     "Start a chat with a friend's username. Your messages reach them even
     when they're offline."
   - **Result:** [ ] Pass [ ] Fail

## 3. Sign in

1. **Open sign-in:** from Welcome, tap **I already have an account**.
   - **Expected:** "Welcome back" over "Sign in with your username.", with
     **Sign in**, "Forgot password?", "New here? Create account" and "Have a
     code? Verify email".
   - **Result:** [ ] Pass [ ] Fail
2. **Wrong password:** enter `<handle>` and a wrong password, tap **Sign in**.
   - **Expected:** banner "Wrong username or password." The form stays usable.
   - **Result:** [ ] Pass [ ] Fail
3. **Correct password:** enter the right password and tap **Sign in**.
   - **Expected:** Chats opens with the chat list, or the empty state from
     step 2.9; no error banner.
   - **Result:** [ ] Pass [ ] Fail
4. **Sign in on the second phone:** repeat steps 2.1 and 3.1–3.3 on phone B
   with the second account.
   - **Expected:** phone B signs in to the same server, and its Chats is
     empty or shows the same chats as the server.
   - **Result:** [ ] Pass [ ] Fail

## 4. Reset the password

1. **Open reset:** on Sign in, tap **Forgot password?**.
   - **Expected:** "Reset your password", body "Enter your account's email.
     We'll send a 6-digit code.", button **Send code**.
   - **Result:** [ ] Pass [ ] Fail
2. **Request the code:** enter `<email>` and tap **Send code**.
   - **Expected:** the reset screen "Enter your code", body "If an account
     uses `<masked email>`, we've sent it a 6-digit code." The same screen
     appears for an unknown email, with no hint that the account is missing.
   - **Result:** [ ] Pass [ ] Fail
3. **Set the password:** enter the code from the email and a new password of
   at least 10 characters, then tap **Set new password**.
   - **Expected:** "Password updated" over "You've been signed out
     everywhere. Sign in with your new password.", with a **Sign in** button.
   - **Result:** [ ] Pass [ ] Fail
4. **Old and new password:** sign in with the old password, then the new one.
   - **Expected:** the old password is rejected with "Wrong username or
     password."; the new password signs in. Phone B, still signed in with the
     old session, shows the signed-out banner on Welcome (step 6.4).
   - **Result:** [ ] Pass [ ] Fail

## 5. Chat between two devices

Sign in as `<handle>` on phone A and as the second account on phone B.

1. **New chat:** on phone A tap the **New chat** button.
   - **Expected:** "New chat", search hint `friend_username`, body "Relay
     finds people by their exact username. Ask your friend for theirs."
   - **Result:** [ ] Pass [ ] Fail
2. **Unknown handle:** type a handle nobody owns.
   - **Expected:** "No one's using @`<handle>`" over "Check the spelling, or
     ask your friend to sign up first."
   - **Result:** [ ] Pass [ ] Fail
3. **Your own handle:** type your own handle.
   - **Expected:** "That's you!" over "Try a friend's username instead."
   - **Result:** [ ] Pass [ ] Fail
4. **Known handle:** type phone B's handle.
   - **Expected:** a result row "@`<handle>`" with "Tap to start chatting".
     Tapping opens the conversation and shows "Say hi to @`<handle>`" over
     "Messages are delivered even if they're offline right now."
   - **Result:** [ ] Pass [ ] Fail
5. **Back:** tap Back in the conversation.
   - **Expected:** returns to Chats, and the new chat is listed with "No
     messages yet".
   - **Result:** [ ] Pass [ ] Fail
6. **Send three quick messages:** type and send three short messages.
   - **Expected:** all three appear at once, grouped: the earlier bubbles
     share a tight corner and the last one has the rounded "baton" corner.
     Each starts with a clock and changes to one check when the server
     accepts it.
   - **Result:** [ ] Pass [ ] Fail
7. **Receive on phone B:** look at phone B while phone A is still open.
   - **Expected:** the Chats row shows an unread badge. Opening the chat
     shows the three messages in order and clears the badge.
   - **Result:** [ ] Pass [ ] Fail
8. **Reply from phone B:** send a message back.
   - **Expected:** phone A shows it in the open chat. With phone A on Chats,
     its row shows the unread badge and opening the chat clears it.
   - **Result:** [ ] Pass [ ] Fail
9. **Delivery states:** let phone B open the chat.
   - **Expected:** phone A's sent messages move from one check to two checks
     (delivered), then to two checks in a filled circle (read). Failed sends
     show the error mark and "Not sent · Tap for options".
   - **Result:** [ ] Pass [ ] Fail
10. **Jump to latest:** on phone A, scroll up through older messages, then
    have phone B send a message.
    - **Expected:** the "Jump to latest" button appears with a badge "1 new
      message"; tapping it scrolls down and clears the badge.
    - **Result:** [ ] Pass [ ] Fail
11. **Message actions:** long-press a message, tap **Copy text**, then paste
    it somewhere.
    - **Expected:** snackbar "Copied." and the text is on the clipboard. A
      failed message offers "Try again" and "Delete"; **Delete** asks "Delete
      this message?" over "It was never sent, so only you can see it."
    - **Result:** [ ] Pass [ ] Fail

## 6. Devices list and sign-out

1. **Open You:** on phone A, tap the avatar in the top bar.
   - **Expected:** the header shows "@`<handle>`" and the account email, then
     rows "Devices" (subtitle "Where you're signed in"), "Settings" (subtitle
     "Server, about, licenses") and "Sign out".
   - **Result:** [ ] Pass [ ] Fail
2. **Devices:** tap **Devices**.
   - **Expected:** "Devices" over "You're signed in on 2 devices. Relay
     allows up to 5."; "This device" with "Active now"; "Other devices"
     listing phone B with "Last active <relative>".
   - **Result:** [ ] Pass [ ] Fail
3. **Revoke phone B:** tap **Sign out** on phone B's row, then confirm.
   - **Expected:** the dialog is "Sign out `<device name>`?" over "That device
     will be signed out right away and will need the password to sign back
     in."; confirming animates the row out and shows "<device name> signed
     out."
   - **Result:** [ ] Pass [ ] Fail
4. **Phone B notices:** bring phone B to the foreground, or wait a few
   seconds while it is connected.
   - **Expected:** phone B leaves the chat and shows Welcome with the banner
     "This device was signed out. Sign in again to keep chatting."
   - **Result:** [ ] Pass [ ] Fail
5. **Sign out this device:** on phone A, open You and tap **Sign out**, then
   confirm.
   - **Expected:** the dialog is "Sign out of this device?" over "You'll need
     your username and password to sign back in. Your chats stay on the
     server."; confirming returns to Welcome without the signed-out banner.
   - **Result:** [ ] Pass [ ] Fail
6. **Settings:** open You → Settings.
   - **Expected:** the **Server** section shows the server read-only with
     "Sign out to change the server."; **About** shows "Version `<version>`",
     "Open-source licenses" (a working screen), and **Technical details**,
     which expands to read-only User, Device and Session ids.
   - **Result:** [ ] Pass [ ] Fail

## 7. Offline and reconnect

1. **Send offline:** open a chat, turn on airplane mode, and send a message.
   - **Expected:** the bubble appears immediately with a clock. After about
     two seconds the banner "Waiting for network…" appears above the
     composer.
   - **Result:** [ ] Pass [ ] Fail
2. **Come back online:** turn airplane mode off.
   - **Expected:** the banner may show "Connecting…" or "Updating…", then
     disappears; the message's clock becomes one check and no duplicate is
     sent.
   - **Result:** [ ] Pass [ ] Fail
3. **Kill while pending:** with airplane mode on, send a message, then force
   stop the app; go online and reopen it.
   - **Expected:** the pending message survives the restart, is sent once,
     and reaches phone B.
   - **Result:** [ ] Pass [ ] Fail
4. **Receive after an offline gap:** with phone A offline, send messages from
   phone B, then bring phone A back.
   - **Expected:** the missing messages arrive once, in order, and the unread
     badge matches the number of new messages.
   - **Result:** [ ] Pass [ ] Fail

## 8. Update-required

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

## 9. Dark mode

1. **Cold start in dark:** set the system to dark theme, force stop the app,
   and launch it.
   - **Expected:** the splash, boot screen and Welcome are dark with no white
     flash.
   - **Result:** [ ] Pass [ ] Fail
2. **Every screen:** with the system already dark, switch between Welcome,
   sign-up steps, the code step, Chats, New chat, a conversation, You,
   Devices, Settings and Licenses.
   - **Expected:** the app follows the system theme without a restart;
     incoming and outgoing bubbles, banners, dialogs, the unread badge and the
     composer all stay legible.
   - **Result:** [ ] Pass [ ] Fail
3. **Back to light:** switch the system back to light.
   - **Expected:** the app follows immediately and no screen keeps dark colors.
   - **Result:** [ ] Pass [ ] Fail

## 10. 200% text

1. **Set the largest text:** in Android Settings → Display, set **Font size**
   to the largest value and **Display size** to large (record the values you
   used).
   - **Expected:** every screen from Welcome through Settings reflows with no
     clipped labels, no overflow stripes and no unreachable buttons: Welcome
     and its server chip, sign-up steps and the code field, Chats, New chat, a
     conversation (header, bubbles, composer), You, Devices, Settings,
     Licenses and their dialogs.
   - **Result:** [ ] Pass [ ] Fail
2. **Repeat the main flows at that size:** sign up (section 2), send and
   receive (section 5, steps 4–6), and revoke a device (section 6, steps 2–3).
   - **Expected:** all the same results hold; nothing is cut off and every
     button remains tappable.
   - **Result:** [ ] Pass [ ] Fail
3. **Reset afterwards:** return Font size and Display size to their defaults.
   - **Expected:** the layout returns to normal.
   - **Result:** [ ] Pass [ ] Fail

## 11. Screen reader (TalkBack)

1. **Welcome and auth:** turn TalkBack on and move through Welcome, the
   sign-up steps and the code field.
   - **Expected:** labels and controls are read sensibly. The code field
     announces "N of 6 digits entered" and never reads the digits themselves.
   - **Result:** [ ] Pass [ ] Fail
2. **Chats and a conversation:** move through a chat row and a message bubble.
   - **Expected:** a chat row reads the handle, unread count, time and
     preview; a bubble reads its own text, sender and status ("Sending",
     "Sent", "Delivered", "Read", "Not sent"). Tokens and session ids are
     never announced.
   - **Result:** [ ] Pass [ ] Fail
3. **Turn TalkBack off** when done.
   - **Expected:** no setting is left changed.
   - **Result:** [ ] Pass [ ] Fail
