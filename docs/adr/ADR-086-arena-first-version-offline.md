# ADR-086: Arena's First Version Is Offline

- **Status:** Proposed
- **Date:** 2027-01-02
- **Deciders:** project owner
- **Supersedes:** ADR-085, only in the clauses listed under "What changes in ADR-085"

## Context

ADR-085 accepts Arena with bots and with play on the same Wi-Fi or hotspot. Its build order puts the review of the local connections and a game between two physical phones (stage 4) before any release. The offline game needs neither: that stage protects network code, and a version without this code has nothing for it to protect. `DEC-033` requires a postponed part to be recorded with the owner's approval and a gate for its return.

Two more points of ADR-085 need an answer before a release. Arena's state stays in memory, so stars and settings would be lost whenever the app ends. And the owner has to approve a size limit.

## Decision

Arena is first released offline, for Android, in version 0.4.3. Points 1 and 2 hold for every version until play with friends returns.

1. **What is in it.** Games against bots, the lesson, the cup, races, mazes and all four camera views of ADR-085. Play with friends is postponed, not dropped, and the app shows no button or text that offers it.
2. **What must not be in it.** No `relay-arena-net` crate, no `snow`, none of the permissions `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`, `ACCESS_NETWORK_STATE` and `WAKE_LOCK`, no discovery service and no link that opens or joins a game. Arena opens no network connection. Before publishing, a check reads each finished APK and refuses it if
   - its permissions are not exactly those on a fixed list, which is the list of 0.4.2;
   - it holds a native library that is not on a fixed list;
   - its manifest has a component or link filter that is not on a fixed list; or
   - its code names Android's discovery service, the multicast lock or the Noise protocol.

   A second check refuses `snow` and `relay-arena-net` in `Cargo.lock`. If another part of Relay later needs a permission, library or component, its own pull request changes the lists and says why.
3. **When friends return.** Only when stage 4 of ADR-085 is done as written there: an independent review of local security and the handshake without open blockers; the tests with malformed and repeated packets, loss, disconnects and incompatible versions; and a complete game between two physical phones, once on Wi-Fi and once on a hotspot. Emulators or one phone with simulated friends do not count. The pull request that brings the code into a release links this evidence, and the checks of point 2 change only there. The target return gate is G8. If stage 4 is not done by then, the owner decides again.
4. **One small file.** Arena keeps the player's progress, figure and settings in one file in the app's private storage.
   - *It holds* stars, finished lesson steps, the state of the cup, the chosen figure, the last chosen game and level, camera view, controls and sound. A running game stays in memory.
   - *It never holds* names, neither the player's nor anyone else's, addresses, account data, device IDs, messages, keys, dates or playing times. It is never sent or logged (`SEC-001`).
   - *Size:* at most 16 KiB. It is replaced in one step, so a crash leaves the old or the new file.
   - *Broken, too big or with values out of range:* Arena starts with fresh progress and says once that the earlier progress could not be read. *From an older version:* it is converted. *From a newer version:* it is left untouched, and Arena plays from memory and says that nothing is saved. If saving fails, the game goes on and says so. None of this stops Relay from starting.
   - *Backup:* none. Relay already excludes all its data from Android's backup and device transfer; the file gets no exception.
   - *Removal:* like guest progress in Campfire (ADR-083), it belongs to the phone and not to an account. Signing in, signing out and deleting an account do not change it. "Clear game progress" in Arena asks first and then deletes it. Removing the app or its data deletes it too.
   - *Protection:* only Android's app sandbox. ADR-083 encrypts guest puzzles, which hold what was played and when. This file has no dates and nothing about a person, like the small private files of ADR-073, ADR-074 and ADR-077.
5. **Size.** Arena may add at most 8 MB to each APK for one processor type and at most 24 MB to the universal APK (1 MB is 1,000,000 bytes). Both builds are made from the same commit with the same settings and key, one with Arena and one without. The release check compares the finished files with these limits; installed sizes are measured and recorded as well. Above a limit there is no release until Arena is smaller or the owner decides on another limit. The 300 MiB limit for updates stays.

### What changes in ADR-085

- Decision 1, "or choose to play with friends on the same Wi-Fi or hotspot without a server or internet": postponed until point 3 is met.
- Decision 1, "Arena game state stays in memory, an exception to `ARC-029` for Arena only": now only for a running game. The file of point 4 is a second exception to `ARC-029` and a fourth one to `UID-033`.
- Decision 4, "based on those measurements": the limit of point 5 is set first, and the measurements must stay within it.
- The sentence "Build in this order": stage 5 and the release follow stage 3; stage 4 comes before the release that brings friends.

Everything else in ADR-085 stays, including Decision 5 for the day friends return. On acceptance, its status line links here, and `ARC-029` and `UID-033` name the file. `SEC-023` and `SEC-039` stay as they are.

## Consequences

- **Positive:** People can play sooner. The first version asks for no new permission and opens no new way into the phone. Progress survives a restart.
- **Negative:** No play with friends yet. Everybody who uses the phone sees the same progress, and it is lost with the phone. The checks need upkeep with every new library or component. Arena's native code can still end the app if it crashes (ADR-085).

## Alternatives considered

- **Wait for play with friends:** keeps the order of ADR-085, but holds back a game that does not need the missing tests.
- **Ship the friends code switched off:** the unreviewed code and its permissions would still reach every phone.
- **Keep everything in memory:** needs no exception, but stars and settings are lost at each restart.
- **The encrypted guest or account database:** the same way as Campfire, but it ties the game to the key store, the schema and its migrations, and a fault there could touch Relay's own data. It would protect only stars and settings.
- **No fixed size limit:** the download could grow unnoticed.

## Revisit when

Stage 4 is done, a limit is exceeded, the file needs more than settings and progress, progress should move to an account or a new phone, or Arena comes to iOS.

## Related rules

- `DEC-001`, `DEC-003`, `DEC-009`, `DEC-012`, `DEC-033`, `ARC-029`, `UID-033`, `SEC-001`, `REL-001`; ADR-073, ADR-074, ADR-077, ADR-083, ADR-085.
