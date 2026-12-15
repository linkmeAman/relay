# Increment 1b: 1:1 chat on a local server

## Prerequisites

1. Ensure `.env` exists from `.env.example` (see [increment-1a.md](increment-1a.md)).
2. If `scripts/dev.sh` was already running from Increment 1a, stop it (`Ctrl-C`) and run `scripts/dev.sh` again from the repository root so it rebuilds `relay-server` and applies the `0002_chat.sql` migration. Leave it running in its terminal.
3. Build the CLI binary:

   ```sh
   cargo build -p relay-cli
   ```

   The executable is `./target/debug/relay`.

## Try it with two terminals

When both users run on the same Mac, give each terminal its own `RELAY_CONFIG_DIR` (created automatically with `0700` permissions) so they do not overwrite each other's `session.json`:

- **Terminal 1 (Alice):**
  ```sh
  export RELAY_CONFIG_DIR="$HOME/.config/relay-alice"
  ```
- **Terminal 2 (Bob):**
  ```sh
  export RELAY_CONFIG_DIR="$HOME/.config/relay-bob"
  ```

### 1. Register, verify, and log in both users

In Terminal 1 (`alice`) and Terminal 2 (`bob`), register and verify each account using the verification token from Mailpit (`http://127.0.0.1:8025`), then log in:

```sh
# Terminal 1 (alice)
printf '<alice-password>\n' | ./target/debug/relay register alice alice@example.test
./target/debug/relay verify <alice-token-from-Mailpit>
printf '<alice-password>\n' | ./target/debug/relay login alice

# Terminal 2 (bob)
printf '<bob-password>\n' | ./target/debug/relay register bob bob@example.test
./target/debug/relay verify <bob-token-from-Mailpit>
printf '<bob-password>\n' | ./target/debug/relay login bob
```

### 2. Open and list the 1:1 chat

In Terminal 1 (`alice`), open a direct chat with `bob`, then list chats from both terminals:

```sh
# Terminal 1 (alice)
./target/debug/relay open bob
./target/debug/relay chats

# Terminal 2 (bob)
./target/debug/relay chats
```

`open` prints tab-separated `<chat-id>`, `bob`, and `new` (or `existing` on repeat calls). Copy `<chat-id>` for the commands below.

### 3. Stream live events and send messages

Start `listen` in Terminal 2 (`bob`), then send messages from Terminal 1 (`alice`):

```sh
# Terminal 2 (bob)
./target/debug/relay listen
```

Once Terminal 2 prints `caught up at <seq>`, send from Terminal 1:

```sh
# Terminal 1 (alice)
./target/debug/relay send <chat-id> hello-1
./target/debug/relay send <chat-id> hello-2
```

Terminal 1 prints `sent` with `#1` / `#2` and the message ID. Terminal 2 prints each live `event` line (`message.new`, `<chat-id>`, `#<seq>`) and saves the cursor to `session.json`.

Press `Ctrl-C` in Terminal 2 to stop `listen`, then run `./target/debug/relay listen` again: it resumes from the saved cursor and prints `caught up at <seq>` without replaying `#1` or `#2`.

> [!NOTE]
> `listen` can keep running while `send`, `history` or `refresh` run from the same `RELAY_CONFIG_DIR`: session updates take a lock (`session.lock`). The server keeps one WebSocket per device, so each `send` briefly replaces the listener's socket. The listener checks its session, keeps it, and reconnects after about 2 s to show the missed messages. Two `listen` processes on one login keep replacing each other; the listener stops after 3 replacements within 60 s. Use a separate login (another `RELAY_CONFIG_DIR`) for a second listener.

### 4. Reply and inspect history

Stop `listen` in Terminal 2 (`Ctrl-C`), send a reply as Bob, and check history:

```sh
# Terminal 2 (bob)
./target/debug/relay send <chat-id> hello-3
./target/debug/relay history <chat-id>
```

`history` prints messages oldest-to-newest (`#1`, `#2`, `#3`) with `them` for Alice's messages and `me` for Bob's reply. If a chat has more than 50 messages, pass the sequence number printed on the `more: relay history <chat-id> <seq>` line to page older messages.

## Automated smoke test

Run the self-contained smoke test from the repository root:

```sh
scripts/smoke-increment-1b.sh
```

The script starts throwaway Podman PostgreSQL and Mailpit containers and a private `relay-server` on random localhost ports, runs migrations, verifies two-user chat (`open`, `chats`, live `listen`, `send`, cursor resume, `history`) and non-member send rejection, and removes its throwaway containers and server process on exit without touching `.env` or any running `scripts/dev.sh` stack.
