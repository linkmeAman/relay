# ADR-074: In-App Updates on Android

- **Status:** Accepted (owner, 2026-12-28); partially superseded by [ADR-085](ADR-085-arena-game.md) (Decision 4, only for Arena's local discovery and connections)
- **Date:** 2026-12-27
- **Deciders:** project owner

## Context

Relay is installed by hand from GitHub pre-releases (ADR-038). Nobody is told about a new version, and the page "Update required" (UID-022) offers no way on. The owner wants people to be told, to download in the background if they agree, and to have the update installed when Relay is closed.

Facts that limit the design (Android documentation and Android source, main branch, read 2026-12-27):

- An app may update itself without a question on Android 12 or newer if the user allowed it to install apps, it declares `UPDATE_PACKAGES_WITHOUT_USER_ACTION` and its target SDK is recent enough (35 for Android 17; Relay has 36). Android may still ask. Older versions always ask.
- Installing ends the app, and Android does not open it again.
- `commitSessionAfterInstallConstraintsAreMet` (Android 14) refuses an app that is not its own recorded installer. That is every copy installed by hand. It also stops waiting when the app's process ends.
- Android accepts an update only with the same signing key, and no older version over a newer one.
- `DownloadManager` runs in the system, continues after the app is closed or the phone restarts, and follows up to five redirects. GitHub answers a release download with one redirect.
- Developer verification starts worldwide in January 2027 and grows over several months. Where it applies, updates of an unregistered app fail, except over ADB or after the user's "advanced flow".

## Decision

1. **Announcement.** One small JSON file says which version is offered: format number, version name, build number, lowest Android version, at most two short lines of news, and name, size and SHA-256 of each APK. It is a file in this repository, published with GitHub Pages. It changes only through a reviewed pull request after the phone test of the published release; the release workflow never changes it. A check compares it with the real release files, their signer and their build number. A release is offered only when it works with every server version still supported, because the offer also reaches people on servers that others run.
2. **Check.** `relay-network` fetches the file over HTTPS without redirects, at most 16 KB, without account, device or version data. It works without a session and without an open database. The address is fixed when the app is built, never taken from a chat server. Without an address there is no update feature: local builds, Relay Taste and iOS. Relay checks when it is opened, at most once a day, and when the user asks; while an update is waiting to be installed, at every opening.
3. **Offer.** A higher build number shows a card with *Update* and *Later* (three days for that version). Settings has "Check for updates". The page "Update required" offers the same update, or says that there is none yet. So does "Relay can't start"; when the Rust library itself can't be loaded, that page has a link to the releases instead. News is shown as plain text without links.
4. **Download.** After *Update*, a small Kotlin part gives the APK to `DownloadManager`, stored in Relay's own folder. Wi-Fi only, unless the user agrees to mobile data after seeing the size; never while roaming. The address is a fixed release prefix from the build plus the version and file name, so the JSON can't name another host. This hand-over is the only network use outside `relay-network`; Dart gets no HTTP client.
5. **Install.** Relay copies the APK into an install session for its own package name and checks size and SHA-256 of the bytes it copies. A wrong file is deleted and never installed. Then one of two ways:
   - *When Relay is closed:* a system job (`JobScheduler`) runs about five minutes after Relay left the screen. It installs only if Relay is still not visible, someone is signed in, Android 12 or newer runs and the offer was confirmed in the last 24 hours. Opening Relay cancels the job and gives up a session that is not committed yet; the job looks again directly before the commit, so that Relay isn't ended while somebody uses it.
   - *Install now:* a button that says that Relay closes and has to be opened again.

   The session asks for an installation without user action (`USER_ACTION_NOT_REQUIRED`). If Android wants a confirmation all the same, Relay gives up that session and shows *Install now* at the next opening, which makes a new one. It never opens a dialog from the background.
6. **State.** Offered version, *Later*, download number and last result are kept in a private Android preference file, because the job runs without the engine. This is a second exception to UID-033. It holds no account data and survives signing out.
7. **Release files.** A release has one APK for each processor type and the universal APK for the first installation. All have the same build number, without Flutter's addition per type, so any file can replace any older one and the limit of 1000 (ADR-033) stays. The app picks its type and otherwise the universal file.
8. **Signing.** The JSON gets no signature of its own. A forged one can hide an update or offer another genuine Relay release, but can't install foreign code. The signing key becomes more important, because its files install without a question: before the first announcement, the signing secrets move to a GitHub environment that needs the owner's approval for each run.
9. **Bad release.** Removing it from the JSON stops new offers, and Relay deletes a waiting download that is no longer offered at its next check. A phone that can't check doesn't install it either, once the last confirmation is older than 24 hours. Phones that have it need a fixed version with a higher build number. There is no way back, because the local database only moves forward (CE-023, CE-024).
10. **Condition.** The feature is not released before `dev.relay.app` is registered with the release key for developer verification.

On acceptance this ADR replaces only the "one universal APK" and its file list in ADR-039 (and ADR-033 Decision 3), and the statement in ADR-073 Decision 6, carried into UID-033, that the look is the only exception. Status lines and UID-033 are updated, and UID-038 names the hand-over of Decision 4. ADR-033 Decision 5, ADR-037 and ADR-038 stay.

## Consequences

- **Positive:**
  - People stay up to date without looking for files. A 64-bit phone downloads about 34 MB instead of 94 MB (measured on v0.2.0).
  - No new package and no new server. The old version keeps working whenever a step fails.
- **Negative:**
  - Relay asks for the right to install apps, which some people and security apps distrust.
  - GitHub sees the IP address of every phone that checks.
  - Each release needs a second small pull request, and a bad one reaches phones faster.
  - The first version with this feature must be installed by hand. Phones that stop background jobs install only with the button.

## Alternatives considered

- **Android's install constraints instead of a job:** made for this, but refuse copies installed by hand and end with the process.
- **Install at once when Relay leaves the screen:** would end Relay while someone only looks up a code in the email app.
- **Download in `relay-network`:** keeps one network owner, but stops when Android ends the app.
- **JSON as a release file:** GitHub redirects it, `releases/latest` skips pre-releases, and a fixed release would have to be changed in place.
- **JSON on the owner's server or a chat server:** the first is not always on; the second can be run by anybody.
- **Signed JSON:** a second key to keep, for little gain over Android's own key check.
- **Google Play or another store:** updates for free, but needs an account, a review and a new way of distribution.

## Revisit when

- Relay goes to Google Play or another store; that build must not contain this feature.
- Android or developer verification changes the rules for self-updates, or a stable domain replaces GitHub Pages.
- A bad release reaches phones, or updates in steps or without asking are wanted.

## Related rules

- `docs/governance/06_client_engine.md` (`CE-002`, `CE-023` to `CE-026`, `CE-048`), `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-023`, `SEC-032`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-014`, `UID-022`, `UID-033`, `UID-038`, `UID-039`), `docs/governance/07_ui_structure.md` (`UIA-036`, `UIA-037`)
- `docs/governance/13_workflow.md` (`WF-035`), `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-006`, `DEC-012`)
