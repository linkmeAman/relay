# ADR-086: Arena's First Public Version

- **Status:** Accepted (owner, 2027-01-02, in chat: the first public version may come out offline with one small unencrypted private file and the size limit, "but must playable with friends")
- **Date:** 2027-01-02
- **Deciders:** project owner
- **Supersedes:** ADR-085, only in the clauses listed under "What changes in ADR-085"

## Context

ADR-085 accepts Arena with bots and with friends on the same Wi-Fi or hotspot. Its build order puts the security review of the local connections and a game between two physical phones (stage 4) before any release. That stage protects network code; an offline version without this code does not need it. `DEC-033` requires a postponed part to be recorded with the owner's approval, which is given by accepting this ADR, and a gate for its return.

ADR-085 also leaves two points open for a release: Arena's state stays in memory, so progress is lost whenever the app ends, and the owner has to approve a size limit.

## Decision

Arena's first public version may come out offline, before play with friends is ready. It is planned for 0.4.3 on Android. Three conditions apply.

### 1. Play with friends follows

- Arena must become playable with friends. Work on it goes on in parallel, and it is released with the first version after stage 4 of ADR-085 is complete as written there, including a game between two physical phones on Wi-Fi and on a hotspot. Emulators or simulated friends do not replace the two phones. The target return gate is G8; if stage 4 is not complete by then, the owner decides again.
- If stage 4 is complete before the first public version, that version may already contain play with friends. The exclusions below then do not apply.
- Until then a release contains no `relay-arena-net`, no `snow`, none of the permissions `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`, `ACCESS_NETWORK_STATE` and `WAKE_LOCK` for Arena, no discovery service and no link into a game. Arena opens no network connection, and the app does not offer play with friends. The code may be in the repository, but not in the release build. `snow` enters the repository only after its review under `SEC-043`.

Before each such release these checks must pass:

| Check | What it proves | What it does not prove |
|---|---|---|
| Dependency graph of the release build, for each processor type and with its features | `snow` and `relay-arena-net` are not built into Relay's Rust libraries | That no other code opens a connection |
| Each finished APK against exact lists of permissions, native libraries and manifest components with their link filters | No added permission, library, service or game link is packaged | What the code inside a permitted library does; Relay already has `INTERNET` |
| Source review, and offline play tested with a watch on connections | Arena has no network code that the review or test could find | Absence in every case |
| Search in the APK for names of discovery and Noise code | Nothing by itself; a hit stops the release | Shrinking can rename or remove names, so no hit is not proof |

`Cargo.lock` is not checked, because it also lists packages that are not shipped. Another part of Relay may change the exact lists in its own reviewed pull request. Arena's exclusions end only with stage 4.

### 2. One small private file

- Arena keeps the stars, the cup, the chosen figure and the settings (with the finished lesson steps and hints) in one file in the app's private storage, at most 16 KiB. A running game stays in memory.
- The file never holds names, addresses, account data, device IDs, messages, keys, dates or playing times. It is never sent or logged (`SEC-001`).
- It is not encrypted; Android's app sandbox protects it. ADR-083 encrypts guest puzzles, which show what was played and when. This file holds neither dates nor personal data, like the small private files of ADR-073, ADR-074 and ADR-077.
- As with guest progress in ADR-083, it belongs to the phone, not to an account: everybody who uses the phone shares it, and signing in, signing out or deleting an account does not change it. "Clear game progress" deletes it after a confirmation; removing the app or its data deletes it too. Relay's existing exclusion from Android backup and device transfer covers it.
- Saving must not leave a half-written file. A file that is broken, too big or from a newer version is never overwritten: it is kept aside until the player confirms "Clear game progress" or a new file has been saved beside it. The player is told, can go on playing, and Relay is not affected.

### 3. A size limit

Arena may add at most 8 MB to the APK for each processor type and at most 24 MB to the universal APK (1 MB is 1,000,000 bytes), compared with the same build without Arena. This is checked before release; installed sizes are recorded too. Above the limit there is no release unless the owner decides on another one. The 300 MiB update limit stays.

### What changes in ADR-085

| Clause of ADR-085 | Until the release with friends | What stays for the offline version |
|---|---|---|
| Decision 1, "or choose to play with friends …" | postponed | offline play, both entry points, camera views, the warning before leaving |
| Decision 1, "Arena game state stays in memory" | replaced by condition 2, also afterwards | a running game stays in memory |
| Decision 4, the four permissions and asking for consent | postponed | no camera permission; measuring sizes |
| Decision 4, a size limit "based on those measurements" | replaced by condition 3, also afterwards | the owner's approval of the limit |
| Decision 5, the `relay-arena-net` crate, discovery, address limits, Noise with `snow`, comparing digits or the QR code, accepting players, limits for peers and packets, and the explanation about strangers and hosts | postponed | no use of Relay's credentials, keys or connections; no logging of game names, addresses or secrets |
| Decision 5, the packet tests and the independent handshake review "before release" | postponed; due before the release with friends | the `SEC-043` review of every new dependency before it is accepted, `snow` included |
| Decision 6, privacy and store disclosures "for local play" | postponed | disclosures for the offline game and its file; asset rights; every other part of Decision 6 |
| Build order, stage 4 | postponed; the offline release follows stages 1, 2, 3 and 5 | stage 5, without the disclosures for local play |

Everything else in ADR-085 stays. All postponed clauses apply unchanged to the release with friends. On acceptance, the status line of ADR-085 links here, and `ARC-029` and `UID-033` name the file as an exception. `SEC-023` and `SEC-039` do not change.

## Consequences

- **Positive:** People can play sooner, without new permissions, and keep their progress after a restart. Unreviewed network code reaches no phone.
- **Negative:** Play with friends may come later than the game. Progress is shared on the phone and lost with it. The lists need care with every new library or component. A native crash can still end the app.

## Alternatives considered

- **Wait for play with friends:** holds back a game that does not need the missing tests.
- **Ship the friends code switched off:** unreviewed code and its permissions would still reach every phone.
- **Keep everything in memory:** needs no exception, but progress is lost at each restart.
- **Relay's encrypted database:** protects more, but ties the game to the key store and migrations, for data that is not personal.

## Revisit when

Stage 4 is complete, G8 comes near without it, the size limit is exceeded, the file needs other data, progress should move to an account or a new phone, or Arena comes to iOS.

## Related rules

- `DEC-001`, `DEC-003`, `DEC-009`, `DEC-011`, `DEC-012`, `DEC-033`, `ARC-029`, `UID-033`, `SEC-001`, `SEC-023`, `SEC-039`, `SEC-043`; ADR-073, ADR-074, ADR-077, ADR-083, ADR-085.
