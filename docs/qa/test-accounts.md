# Test accounts for agents and local runs

Local QA runs use throwaway accounts on a local test server, with the local test mail service (Mailpit) as the inbox. This page defines the roles and the rules for creating and using them. It contains placeholders only (`SEC-001`). The real handles, emails and passwords for a run live outside the repository, in a private file the owner controls. Read that file before any login, and never copy its values into the repository, a commit, a PR or a log.

## Roles

| Role | Lives on | Used for |
|---|---|---|
| `A` | The phone (`dev.relay.app`) | The account under test in [phone-test.md](phone-test.md) |
| `A-ctl` | A CLI profile logged in as `A` | Listing `A`'s devices and revoking the phone's device (remote sign-out) |
| `B` | A CLI profile (`RELAY_CONFIG_DIR`) running `relay listen` | The chat peer |
| `B2` | A second CLI profile logged in as `B` | Sending as `B` while `B`'s listener runs. One profile can hold only one connection, so `relay send` on the listener's profile is refused |

Accounts exist only in the database they were registered in. A fresh database means registering every role again.

## Creating an account

1. Register: on the phone, use **Create account** ([phone-test section 3](phone-test.md#3-sign-up-with-an-email-code-account-a)). On the CLI, run `relay register <handle> <email>` with the password on stdin.
2. Read the 6-digit code from the local test mail service for `<email>`. It should arrive within a second of the register response.
3. Verify and choose the password (ADR-051): on the phone, enter the code and the account password on the code step, then tap **Verify email and set password**. On the CLI, run `relay verify --email <email> <code>` with that password on stdin. If it answers `handle_taken`, run it again with `--handle <replacement>`.
4. Sign in with the handle (not the email) and the password chosen at verification. The password given at registration never signs in. The CLI reads passwords from stdin and never takes one as an argument.

Passwords must be at least 10 characters. Use random alphanumeric passwords, so `adb shell input text` needs no escaping.

## Codes and limits

- Codes expire. A resend inside the 60-second cooldown returns the generic "a new one is on its way" message and sends nothing. At most 5 codes per hour per account (ADR-031).
- Never try more than two codes, and never try the same code twice. Request a new code instead. The one exception is a retry after `handle_taken`: the code was right and stays usable, so send it again with another handle.

## Expected error codes

| Code | App text | Meaning |
|---|---|---|
| `invalid_credentials` | "Wrong username or password." | Wrong handle or password, the account is not verified yet, or it is not in this database |
| `handle_taken` | "@<handle> is taken. Try another." at registration; "That username is taken. Choose another; your password will be set when verification succeeds." at verification | Another verified account holds the handle; the code stays usable until it expires |
| `invalid_code` | "That code didn't work. Check it, or send a new one." | Wrong or expired code |
| `rate_limited` (`Retry-After` header; `retry_after_ms` on the WebSocket) | "Too many attempts. Wait a moment and try again." at sign-in and sign-up | Wait the given time, then retry once |
| WebSocket close `4002` | "This device was signed out. Sign in again to keep chatting." | The device or session was revoked |

## Stop rule

If a login fails twice with the documented credentials, **stop** and report the server's `/v1/auth/login` status codes. Do not guess other passwords and do not register a duplicate account. First check whether the account exists in the current database: list `handle` and `email_verified_at` from the `users` table.

## Driving the phone

- Use `adb -s <serial>`, because the phone may also be visible over wireless debugging.
- The password manager's autofill sheet can appear when a field gets focus, offering saved logins. Never screenshot it. Dismiss it with Cancel or Back, tap the field again, then type.
- `adb shell input text` reaches the field only while the keyboard is shown. After an error banner, the first typed character removes the banner, and the rest of a bulk `input text` can be lost. Before tapping **Sign in**, use **Show password** and a UI dump to confirm the field length (never print the value).
