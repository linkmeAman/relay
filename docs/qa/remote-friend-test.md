# Remote friend test

Two Android phones in different cities can test through the owner's temporary HTTPS tunnel. This is limited to ADR-033 D1 development testing; the owner must first record the D1 reasoning in `docs/gates/G2.md`. Use test messages, not sensitive information: the tunnel exposes the dev server to anyone with the URL.

The server enforces in-process rate limits (ADR-049): login 10 attempts per 15 minutes per handle and IP plus the ADR-047 failure delay, registration 5 per hour per IP, WebSocket connects 20 per minute per IP, per-user `message.send` burst 20 refilling 5 per second, per-connection inbound frames 50 per second sustained with burst 100, and ADR-031 resend/reset limits of one code per 60 seconds and at most 5 per hour per user and purpose. The HTTP and WebSocket rate-limit counters are in process; email-code resend windows are stored in PostgreSQL.

## Owner: prepare the server and email

1. Follow the server setup in the [root README](../../README.md): configure `.env` from `.env.example` with valid database and token-key settings, then run from the repository root:

   ```sh
   ./scripts/dev.sh
   ```

   Keep this terminal open. The script starts Postgres and Mailpit, migrates and starts the local server. Protect `.env` and signing keys; never share their contents.
2. **Needs owner decision:** use real email delivery or relay codes by phone. The server accepts `RELAY_SMTP_URL` and `RELAY_SMTP_FROM` in `.env` (ADR-023/031); a real provider needs an account, verified sender, credentials and a provider-compatible URL. Use `smtps` or `tls=required` for a remote provider, never plaintext. Verify delivery to both inboxes before relying on it. The provider and exact settings have not been selected. Alternatively keep the local Mailpit configuration, open `http://127.0.0.1:8025` on the server machine, and read the friend's six-digit code to them privately by phone. Verification codes expire in 30 minutes; a newly issued code invalidates older ones. Never expose Mailpit through the tunnel.
3. Install the tunnel tool once, then start it in another terminal:

   ```sh
   brew install cloudflared
   cloudflared tunnel --url http://localhost:8080
   ```

   Copy the displayed `https://<random-words>.trycloudflare.com` URL. Keep both terminals open and the server machine awake. Stop the tunnel with Ctrl-C when finished. A restart creates a different URL; both people must enter the new one.

## Both people: install and sign in

1. Download the APK and `SHA256SUMS.txt` from the public GitHub Releases page at `https://github.com/<owner>/<repo>/releases` ([ADR-038](../adr/ADR-038-public-repository-and-release-distribution.md), Accepted). Verify the checksum and signer as in the [release procedure](../release.md) before installing. Obtain the expected signer fingerprint from the owner over a separate trusted channel.
2. Open the APK, allow **Install unknown apps** for the app opening it when Android prompts, and install. Open Relay, tap the **Server** chip on Welcome, enter the shared `https://<server address>` and tap **Save**.
3. Each person selects **Create account**, chooses a unique username, enters their email and a sign-up password of at least 10 characters, then enters the latest six-digit verification code and chooses the password they will sign in with (ADR-051). Never send passwords or codes in feedback. Exchange usernames verbally.
4. In Chats, tap **New chat**, enter the other person's exact username, tap the result and open the conversation.

## On the call

For each step record pass/fail and what happened, including how long recovery took.

1. With both apps open, send short messages in both directions; confirm each arrives and the sender's status changes.
2. Close and reopen each app; check the conversation and send again.
3. Enable airplane mode on one phone, then disable it; try messages again after connectivity returns. Record any stalled reconnect or pending message; retry by reopening the app if needed.
4. Switch Wi-Fi to mobile data and back; repeat send/receive and record recovery. Network changes can stall until a restart.
5. Sign out using **You**, then sign back in; check the conversation and exchange another message.
6. Enable dark mode and set Android text size to 200%; check that sign-in, chat and controls remain readable and usable.

Send the owner step numbers, pass/fail, approximate times, phone model, Android and app versions, network type and a redacted screenshot if useful. Do not include message text, email addresses, passwords, codes, tokens or the tunnel URL in feedback. The repository is public: never put the tunnel URL, emails or test results in GitHub issues or pull requests.

## Troubleshooting

- If the server cannot be reached, confirm both server and tunnel are running, the machine is awake, and both phones have the current HTTPS URL. Check connectivity on each phone.
- Mailpit only receives messages on the owner's machine; use the phone-code alternative or configure the chosen real SMTP provider. Check spam and request a fresh code when needed.
- No push notifications exist yet: keep Relay open and connected. Sleep or backgrounding can interrupt delivery.
- Network-change recovery can still wait for the 15 s WebSocket connect timeout and reconnect backoff (the Android network-change callback in ADR-036 is deferred). Restart the app if recovery stalls and report the failure rather than assuming the message was lost.
- Android backup can restore an unusable encrypted database key or secure storage. Do not clear data or reinstall to troubleshoot without considering possible local data loss.
