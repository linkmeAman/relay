# Increment 1a: accounts on a local server

1. Copy `.env.example` to `.env`. Set `RELAY_DEV_DB_PASSWORD` and the password in `RELAY_DATABASE_URL` to the same local development password. Use URL-safe characters in the password.
2. Run `scripts/dev.sh` from the repository root. Leave it running in its terminal; it starts PostgreSQL and Mailpit, creates a private signing key if needed, applies migrations, and starts the server.
3. In another terminal, run `cargo build -p relay-cli`. The executable is `target/debug/relay`; the commands below use `relay` to mean that executable.
4. Run `relay register <handle> <email>` and enter a password when prompted. Open Mailpit at http://127.0.0.1:8025, open the verification message, and copy the token from its link. Run `relay verify <token>`.
5. Run `relay login <handle>`, then `relay whoami` and `relay devices`.
6. Register and verify a second account as above. Run `relay lookup <second-handle>` while logged in as the first account, then `relay logout`.

Passwords entered interactively may be visible in the terminal. Verification tokens and the signing key are credentials; keep them private.

If a port is busy, stop the conflicting service or adjust the local configuration and compose port mappings. If Podman cannot connect, start its machine with `podman machine start` and retry.
