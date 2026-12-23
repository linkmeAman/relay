# Increment 1a: accounts on a local server

1. Copy `.env.example` to `.env`. Set `RELAY_DEV_DB_PASSWORD` and the password in `RELAY_DATABASE_URL` to the same local development password. Use URL-safe characters in the password.
2. Run `scripts/dev.sh` from the repository root. Leave it running in its terminal; it starts PostgreSQL and Mailpit, creates a private signing key if needed, applies migrations, and starts the server.
3. In another terminal, run `cargo build -p relay-cli` from the repository root. The executable is `./target/debug/relay` (running `relay` alone gives `zsh: command not found` unless it is on your `PATH`). The commands below use `relay` to mean that executable.
4. Run `printf '<sign-up-password>\n' | ./target/debug/relay register <handle> <email>`. Open Mailpit at http://127.0.0.1:8025, open the verification message, and copy the six-digit code (it is the first word of the subject and the first line of the body). Run `printf '<password>\n' | ./target/debug/relay verify --email <email> <code>`: this chooses the password you sign in with (ADR-051); the sign-up password never signs in. If no mail arrives, `./target/debug/relay resend --email <email>` asks for a new code (60 s apart, up to 5 codes per hour including the initial code).
5. Run `printf '<password>\n' | ./target/debug/relay login <handle>` (the handle, not the email), then `./target/debug/relay whoami` and `./target/debug/relay devices`.
6. Register and verify a second account as above. Run `./target/debug/relay lookup <second-handle>` while logged in as the first account. Run `./target/debug/relay logout`: it removes this device and its sessions on the server, so repeated login/logout cycles do not hit the five-device limit.
7. Forgot password: run `./target/debug/relay forgot-password <email>`, copy the six-digit code from the Mailpit reset email's first line, then run `printf '<new-password>\n' | ./target/debug/relay reset-password --email <email> <code>`. The old password stops working and every session and device ends; log in again with the new password. `./target/debug/relay me` shows your handle and email.

## Run on an Android phone over USB

With a `relay-server` running on this Mac and an arm64 Android device connected by USB, `scripts/phone-smoke-increment-1a.sh` builds `relay-cli` for Android, pushes it to `/data/local/tmp/relay-smoke/` over `adb`, forwards `127.0.0.1:8080` to the Mac with `adb reverse`, and runs the same account flow on the phone. It cleans up the phone directory and the port forward on exit. See `scripts/phone-smoke-increment-1a.sh` for the required tools and environment overrides.

Passwords entered interactively may be visible in the terminal. Email codes and the signing key are credentials; keep them private.

If a port is busy, stop the conflicting service or adjust the local configuration and compose port mappings. If Podman cannot connect, start its machine with `podman machine start` and retry.
