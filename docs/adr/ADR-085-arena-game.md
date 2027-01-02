# ADR-085: Arena inside Relay

- **Status:** Proposed
- **Date:** 2027-01-02
- **Deciders:** project owner

## Context

Arena is a 3D game with bots and local play. Its rules, native renderer, offline games and play over the same Wi-Fi or hotspot now exist in a trial app. They have been tested with bots and a second program acting as a friend, but not yet with two real phones. Relay has guest play, chats, reminders, updates and Android releases for three processor types. Adding native graphics and local networking must not put messages at risk.

## Decision

If the owner accepts this ADR, add Arena as an optional part of Relay:

1. **Play.** Open Arena from the first page without an account, or from the chats page when signed in. Play offline against bots, or choose to play with friends on the same Wi-Fi or hotspot without a server or internet. Offline play starts no network; local discovery starts only when chosen. Keep the required-update page's priority. Arena does not sign anyone in or out, clear credentials, or change accounts, chats, Campfire or the server. Game state stays in memory; warn before leaving an unfinished game. The app decides how to offer the above, wide, behind and eyes views.
2. **Boundaries.** Give Arena its own feature folder with `data/`, `application/` and `presentation/`, routes and game crates. This adds `arena` to the `UIA-002` feature list; retain Relay's router, state management and feature isolation. Keep safe game rules separate from sockets and rendering. Use a small reviewed native boundary for graphics and FFI, with documented ownership, lifetimes and threads; do not put unsafe code in the four crates named by `CE-003`, leak Flutter types across `CE-002` boundaries or change existing crate dependencies against `ARC-014`. Load game libraries only on opening Arena and allow the feature to be disabled at build time. A load failure shows an unavailable state without preventing Relay from starting.
3. **Picture and devices.** On Android, use the game's own native renderer in a Flutter-managed texture inside the Arena route. Build and package both renderer and rules libraries for `arm64-v8a`, `armeabi-v7a` and `x86_64` in applicable split and universal APKs. Scope orientation, screen wakefulness, audio and surface resources to play and restore them on exit or failure. Keep Relay's iOS build working; Arena remains unavailable there until its renderer, networking and device tests are proven.
4. **Permissions and size.** The checked-in Android manifests declare none of `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`, `ACCESS_NETWORK_STATE` or `WAKE_LOCK`; adding Arena can add these permissions to the app for everyone. Verify which are needed on supported Android versions, ask for any required consent in context, and keep offline play available after refusal. Do not add camera permission for QR scanning without a separate decision. Measure signed download and installed sizes against the same builds without Arena, for each ABI and the universal APK. Before release the owner must approve a game-specific size limit based on those measurements; every APK must also remain within the existing 300 MiB update limit.
5. **Local safety.** Accept connections only on private or link-local network addresses, including for manual joins; do not connect to public addresses. Discovery alone does not prove identity. Use an established, audited protocol and library for encrypted connections, meeting `SEC-023` and `SEC-039`; the host accepts players deliberately and both players verify matching digits, or use a QR code to authenticate the connection. Limit confirmation time and attempts, peers, packet sizes, rates, allocations and recovery work; validate inputs, reject incompatible versions and disconnect abusive peers. Do not use Relay credentials, or log game names, addresses, secrets or packet contents. Explain that strangers may share the network and a host can cheat.
6. **Protect Relay.** Handle surface loss, backgrounding, interruptions and repeated entry; keep notifications and updates working. Native code runs in Relay's process, so a native crash can still end the app. Prove drafts and pending sends survive process death. Use Relay's localized strings, looks, accessibility and navigation; test changed screens at 200% text. Review asset rights and update privacy and store disclosures for local play before release.

After acceptance, build in this order: (1) align and test the rules, renderer and native interfaces, including determinism and bounds; (2) prove texture lifecycle, load failures and performance on Android and all three ABIs; (3) integrate offline play and both entry points; (4) independently review local security and test malformed traffic, loss, disconnects and incompatible versions, then prove a game between two physical phones on Wi-Fi and hotspot; (5) verify packaging, disabled builds, message recovery, accessibility, privacy disclosures and signed sizes, and obtain the owner's size approval before release. Run applicable governance and release checks for the implementation. No implementation may build on this proposal before acceptance (`DEC-001`).

## Consequences

- **Positive:** People can play without an account or internet, including with nearby friends; the game needs no server changes.
- **Negative:** Native libraries and permissions increase app size and maintenance; local play adds security and battery costs. A native crash can end Relay, a host can cheat, and iOS needs separate work. Two-phone play and the size cost are not yet proven.

## Alternatives considered

- **Separate app:** avoids changes to Relay, but loses the requested entry from Relay.
- **Game engine:** adds another large dependency and integration cost when the trial already has a renderer and rules.
- **Internet server:** needs a service, internet and a different privacy and reliability design.

## Revisit when

Measured size exceeds the owner's limit, texture performance is inadequate, native crashes disrupt messaging, or Arena needs iOS, persistent progress, chat invitations or internet play.

## Related rules

- `DEC-001`, `DEC-011`, `ARC-014`, `ARC-016`, `CE-002`, `CE-003`, `CE-004`, `CE-014`, `UIA-002`, `UIA-003`, `UIA-010`, `UID-011`, `SEC-001`, `SEC-023`, `SEC-031`, `SEC-039`, `SEC-043`, `REL-001`; ADR-073, ADR-074, ADR-076, ADR-083.
