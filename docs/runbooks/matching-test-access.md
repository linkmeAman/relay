# Memes test access (ADR-069)

The authenticated status route and matching access gate use these settings. The server has no round command or taste-data routes yet.

`RELAY_MATCHING` defaults to `false`. Set it to `true` only for the permitted development test; the switch alone admits nobody. `RELAY_MATCHING_OWN_ACCOUNTS` and `RELAY_MATCHING_TESTERS` default to empty. Each is a comma-separated list of user IDs: the first is for accounts used only by the owner, the second for the other approved adults, one account each. Do not put the lists or IDs in logs or public records.

The server rejects malformed settings, duplicate IDs, more than five testers, or more than ten accounts in total. Until the legal advice and owner-approved code change required by ADR-069, rounds may include only the owner's accounts, even when testers are listed. Follow ADR-069's prerequisites before adding any tester.

To change a list, stop all serving instances and the round command, then restart them with the same new list before matching runs again. To stop matching while taste data remains, empty the lists and leave the switch on so people can leave, delete taste data, and report.

## Importing deck cards (ADR-066)

1. Run `migrate` first so the schema (`0012_taste_tables.sql`, `0013_taste_pictures.sql`) is up to date:

   ```sh
   RELAY_DATABASE_URL=<postgres-url> relay-server migrate
   ```

2. Prepare a deck folder containing `cards.json` and the referenced image files inside that folder (no symlinks or paths leaving the folder). Each `cards.json` entry has `id` (UUID), `position` (positive integer), `language` (two lowercase letters), `description` (1–500 characters), `file` (relative path inside the folder), `rights`, and `withdrawn` (`true` or `false`); unknown fields and decks over 1,000 cards are refused. Every picture must be WebP or JPEG by its file header and at most 300 KB (307,200 bytes).
3. Record picture and caption rights in every card's `rights` field before importing (`ADR-066`): use only owned, commissioned, or checked CC0 pictures, and include no faces or user uploads.
4. Import the deck. The command uses only `RELAY_DATABASE_URL` (and optional `RELAY_DB_MAX_CONNECTIONS`) like `migrate` and needs no other server setting:

   ```sh
   RELAY_DATABASE_URL=<postgres-url> relay-server matching-cards <folder>
   ```

   The import runs in one transaction under the shared eligibility barrier, prints only counts, and is idempotent when run twice. Cards are never deleted, `withdrawn_at` is stamped once when `withdrawn` is `true`, and changing the picture of a card that already has answers refuses the whole folder.
   A card that should come back needs a new ID.
