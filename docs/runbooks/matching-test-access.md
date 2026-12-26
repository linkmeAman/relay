# Memes test access (ADR-069)

**Not in use yet:** the server reads and checks these settings, but it has no Memes routes and no round command. The rest describes how they work once those exist.

`RELAY_MATCHING` defaults to `false`. Set it to `true` only for the permitted development test; the switch alone admits nobody. `RELAY_MATCHING_OWN_ACCOUNTS` and `RELAY_MATCHING_TESTERS` default to empty. Each is a comma-separated list of user IDs: the first is for accounts used only by the owner, the second for the other approved adults, one account each. Do not put the lists or IDs in logs or public records.

The server rejects malformed settings, duplicate IDs, more than five testers, or more than ten accounts in total. Until the legal advice and owner-approved code change required by ADR-069, rounds may include only the owner's accounts, even when testers are listed. Follow ADR-069's prerequisites before adding any tester.

To change a list, stop all serving instances and the round command, then restart them with the same new list before matching runs again. To stop matching while taste data remains, empty the lists and leave the switch on so people can leave, delete taste data, and report.
