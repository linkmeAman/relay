# Server copies and recovery (ADR-082)

Keep account deletion and Memes off while using these copies. This daily copy can miss everything since its capture began. It does not meet the continuous backup or recovery targets, and a successful drill does not establish them.

## Prepare

Use a trusted device that is neither the server nor the Mac that will hold the copies: whoever takes that Mac must not get the key with them. On it install `age`, PostgreSQL client tools of the same major version as the server, Python 3 and SSH. Create a private folder and identity:

```sh
umask 077
mkdir -p "$HOME/relay-private"
age-keygen -o "$HOME/relay-private/age-identity"
age-keygen -y "$HOME/relay-private/age-identity"
```

Put the displayed public recipient in the backup configuration. Make two protected offline copies of the identity in separate places; verify both can be read on a trusted device. Never put the identity on the server or on the Mac that holds the copies, not even for a short time. Losing it means losing every encrypted copy.

The backup command has an example configuration: `python3 scripts/backup-server.py --example-config`. Save a filled-in JSON file in a private directory with mode 0600. Set the destination to a private folder on the Mac, the SSH key and verified host-key file to private files (all three local paths must be absolute after expanding `~`), the database and PostgreSQL connection fields to the deployed database, the server release to its actual release, and `files.settings` to the absolute settings file path. Any further file the server needs can be added to `files` under its own short name. Update the release field when the server changes. Use only the public age recipient. Do not list token keys. Install the commands named in the backup script on the server and arrange password-free PostgreSQL access for the restricted backup account. Verify the SSH host key through a trusted separate channel; do not accept an unverified key. Inventory other databases, extensions, tablespaces, disk space and the deployed platform before relying on the copy; unsupported inventory stops the backup.

Save the private configuration as `~/.config/relay/backup.json` for the scheduled job. From the repository root, install the LaunchAgent:

```sh
mkdir -p ~/Library/LaunchAgents && python3 -c 'import pathlib, plistlib, sys; p=plistlib.loads(pathlib.Path("scripts/relay-backup.plist").read_bytes()); p["ProgramArguments"][0]=sys.executable; p["ProgramArguments"][1]=str(pathlib.Path.cwd()/"scripts/backup-server.py"); pathlib.Path(sys.argv[1]).write_bytes(plistlib.dumps(p))' "$HOME/Library/LaunchAgents/org.relay.daily-backup.plist" && launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/org.relay.daily-backup.plist"
```

Keep the repository at that path. The job starts every hour, at the next wake if starts were missed, and when loaded. It makes one good copy per local day from 3:00 a.m. to 3:00 a.m., retrying on later starts if needed. Run `python3 scripts/backup-status.py` from the repository root: it reports the newest intact copy's start and age, whether today's copy is missing, and the last recorded failure if readable. Failure history is only a hint; status succeeds exactly when today's copy is good. Before the first run after 3:00, today's copy is missing. Investigate missing copies promptly. Copies expire after 35 days; a sleeping Mac cannot delete them until it wakes.

To switch off scheduling, run:

```sh
launchctl bootout "gui/$(id -u)" "$HOME/Library/LaunchAgents/org.relay.daily-backup.plist"
rm "$HOME/Library/LaunchAgents/org.relay.daily-backup.plist"
```

The decryption identity must never be on this Mac. These logical copies do not provide the continuous WAL archiving and periodic base backups required by OPS-027; ADR-082 leaves those for stage 2, and the G7 requirement remains open.

The destination must be an empty folder or the backup script's own folder marked with `.relay-backup`. The backup refuses to run if Memes or account deletion is enabled, if a listed file contains token keys, or if a line of the settings file is not one plain `NAME=value`.

The restore counter belongs beside the copies. Before the first ever restore from a new backup destination, use `--init-counter` once with the restore command below. Never initialize a replacement counter after losing the original: an earlier restore may have used a higher value. Preserve this record with the copies; if its history is lost or uncertain, stop and get an owner decision before attempting recovery.

## Restore

1. Keep external access and all service and background workers off. Find the newest complete copy and its capture start time. Determine whether any account was deleted after that point or before deletion was switched off. Reconcile every known prior deletion under ADR-070 before opening; the owner's restored account must be deleted again on an isolated server with deletion temporarily enabled, then deletion turned off. If history is missing or uncertain, stay closed. If Memes had ever been enabled, ADR-064 requires replay of departures and restarts; missing history also blocks opening.
2. Prepare an **empty**, isolated PostgreSQL database on a compatible platform, with the same PostgreSQL major version and enough disk space. No other application or worker may connect. Use a sufficiently privileged PostgreSQL account and configure `PGHOST`, `PGPORT`, `PGUSER`, `PGDATABASE` and a private password file as needed; do not put a password in a command or URL. Restore globals affects roles in the target cluster, so use a dedicated isolated cluster, not a shared one.
3. Do this on the trusted device that holds the identity. Bring the whole copy folder and, if it exists, `last-restore.json` from beside it into a private folder there. Afterwards put the new `last-restore.json` back beside the original copies, also after a failed attempt, and delete the brought copy. Run the following, using a new private settings path. Add `--init-counter` only for the first restore from a new destination as explained above.

   ```sh
   python3 scripts/restore-server.py <copy-folder> <private-age-identity> <new-settings-file>
   ```

   Every further file from `files` is written next to the settings file as `<new-settings-file>.<name>`, readable only by you. The command refuses a damaged copy, incompatible major version, nonempty database, unsafe identity or an existing file at any of these paths. It ends old sessions and codes, clears push registrations, and invalidates old passwords in one transaction. Password fields contain fresh random Argon2id-formatted values; they have no known password. The counter record is written before the transaction commits, so a failed attempt can advance it safely. Database-level settings and privileges, including CONNECT grants, are not restored: reapply and verify them before opening service. The command never prints a key.
4. Make fresh token keys with the command it prints, using a new private path. Adjust the restored settings for the isolated environment and point it at the new keys. Put further files where the settings expect them. Keep all of these files private. Check that schema and picture bytes match the copy. Start a compatible service in isolation, reset a test account by email and send a safe test message. Keep workers isolated while reconciling deletion and Memes history. Only the owner can decide to open access after these checks and reconciliation succeed.
5. If any step fails or is interrupted, keep the service closed. Discard the isolated target database and prepare a new empty one before retrying; restore may have changed roles or loaded part of the database. The new settings file and the further files are removed on failure, but check their paths before retrying. Do not delete or reset the counter. Investigate the failed step and retain the encrypted copy.

Everyone must sign in again after resetting their password by email. Messages sent since the copy are lost. Signing out removes phone drafts and the saved-message list; pending sends and reminders remain. A message accepted after the copy may arrive twice on retry. A chat started after the copy is gone and messages waiting for it cannot be sent or seen. Reused message numbers can make a new message appear already read.

## Drill

On the trusted device, with the copy folder brought there in a private folder (delete it afterwards) and with Podman, `age`, and the local images used by `scripts/isolated_stack.py` available, run:

```sh
python3 scripts/restore-server.py <copy-folder> <private-age-identity> --drill
```

The drill always uses PostgreSQL 17, the version Relay is built and tested with, and refuses a copy from another major version before it starts anything. Test such a copy with the restore steps above instead, in an empty, isolated database of the copy's own major version.

It uses a throwaway isolated PostgreSQL and reports the capture start and elapsed time. The temporary copy and containers are removed when it exits normally. Record the recovery point and time before release and at least quarterly; inspect a compatible service and a safe test message in isolation as part of the full drill. The drill does not involve a phone: that a signed-out phone loads its chats again and then sends its waiting messages is covered by the automated test `a_phone_signed_out_by_a_restored_server_reloads_and_sends_its_queue` in `crates/relay-core/tests/support/snapshot.rs`. A failed drill is not evidence of recoverability. If interrupted, inspect for the uniquely named containers created by that run and remove only those after confirming they are no longer in use.
