# Android release procedure

This procedure follows [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md), [ADR-037](adr/ADR-037-changelog-release-notes.md), [ADR-039](adr/ADR-039-parallel-android-release.md), [ADR-074](adr/ADR-074-in-app-updates.md), WF-035, SEC-023, SEC-032 and CE-048. The owner controls release signing and gate sign-off. For keystore creation, offline backup, and configuration of `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_PASSWORD`, `ANDROID_KEY_ALIAS` and repository variable `ANDROID_SIGNING_CERT_SHA256`, see [release signing](release-signing.md).

## Version and pre-release checklist

Use SemVer `MAJOR.MINOR.PATCH` for the version name and a monotonically increasing Android build number in `apps/mobile/pubspec.yaml` (`version: MAJOR.MINOR.PATCH+BUILD`). Increase both for each release; never reuse a build number and keep it below 1000 (ADR-033). The workflow stops at the start if the number is above 999 or not higher than the number of every other release tag.

- [ ] Confirm the latest `main` and its required checks are green. Merge a reviewed version-bump PR if `apps/mobile/pubspec.yaml` still has the version of the last release.
- [ ] In the version-bump PR, update the required matching section in [CHANGELOG.md](../CHANGELOG.md) and change `## [X.Y.Z] - Unreleased` to `## [X.Y.Z] - YYYY-MM-DD` on release day. The section becomes the release notes (ADR-037).
- [ ] Decide the default server: the current workflow passes no `RELAY_DEFAULT_SERVER_URL`, so it is empty and each tester enters an HTTPS URL. A baked-in URL requires a separately reviewed workflow change; a quick tunnel URL changes at restart.
- [ ] Complete the applicable gate evidence and owner sign-off. Before hand-sharing to at most five named development testers on the owner's dev server, ADR-033 D1 requires the owner to record the chosen development-testing reasoning in `docs/gates/G2.md`. This does not grant G7 tester deployment clearance (REL-001).
- [ ] Historical v0.1.1 to v0.2.0 cutover, only when coming from `v0.1.1`: roll out in this order and record each step outside the repository. Read all of it before you tag; do it after the APK is published and verified, because the phones need that APK:
  1. Build and keep two servers: the readers-only build that the [receipt rollout](runbooks/receipt-writers-rollout.md) requires, from commit `1731633` (the last one before the receipt writers), and the `v0.2.0` server. Record the commit and SHA-256 of each. Verify the readers-only build on a disposable database as that runbook says.
  2. Follow the [authentication cutover](runbooks/auth-cutover-adr-050-051.md): close access and stop the server. With it stopped, the count in [reset past an event that cannot be sent](protocol/README.md#reset-past-an-event-that-cannot-be-sent-adr-056-be-014-pro-038) must be 0. Otherwise stop here and keep the server closed.
  3. Update every phone to the `v0.2.0` APK and every terminal client to a build of the tag `v0.2.0`, or delete it. No `v0.1.1` client may stay in use. Complete the client lists of the [4012 rollout](runbooks/connection-replacement-rollout.md) and of the receipt rollout.
  4. Continue the cutover with the readers-only build as its server `<new>`. After `migrate` the database version is the highest migration of the build you deploy (`8` for this build and for `v0.2.0`), not `6`. Run the checks of the cutover. Ticks stay at one check, and `relay read` can't confirm, until the next step.
  5. Keep access closed and replace that server with the `v0.2.0` server. Run the [phone test](qa/phone-test.md); if it needs a temporary HTTPS address, give that address to nobody else. Then open access for the owner's own installations only. For anyone else, the prerequisite in [step 5 of the cutover](runbooks/auth-cutover-adr-050-051.md#5-record-and-reopen) must be met first. Never start a server older than the readers-only build again.
- [ ] Prepare two phones and the [phone smoke test](qa/phone-test.md); run the post-release test below before sharing with a friend.

## Tag and build

After the PR is merged, from a repository checkout:

```sh
git fetch origin main
git tag v<MAJOR.MINOR.PATCH> origin/main
git push origin v<MAJOR.MINOR.PATCH>
gh run watch
```

Use the exact pubspec version name, including any pre-release suffix; select **Android Release**. Before you tag, list the existing tags with `git tag --list 'v*'`; the new tag must not be one of them. Do not move or reuse a tag.

The [workflow](../.github/workflows/release-android.yml) validates main ancestry, the matching pubspec version and the non-empty changelog section first. Three release-profile Rust ABI builds run in parallel with Flutter analysis and tests, including Linux goldens. After the native builds, the APK job clears `jniLibs`, assembles exactly those three libraries and builds four signed files (ADR-074): the universal APK `relay-v<version>-android.apk` for the first installation, and `relay-v<version>-android-<type>.apk` for `arm64-v8a`, `armeabi-v7a` and `x86_64`. All four have the build number from the pubspec; Flutter's own addition per processor type is switched off, so any file can replace any older one. [`release_apks.py`](../.github/scripts/release_apks.py) then checks each file: signer, package name, version name, build number, processor types inside and target SDK. `SHA256SUMS.txt` lists all four. The job removes signing files even on failure. Once the owner has set up the `release` environment, this job waits for their approval; see [release signing](release-signing.md#4-one-time-move-existing-repository-secrets-into-the-environment). Publication waits for both the APK and Flutter checks and uses the validated notes with `gh release create --verify-tag --notes-file ... --prerelease`. A debug-signed APK fails the signer check.

## Rehearse without publishing

In GitHub, open **Actions → Android Release → Run workflow**, select **main**, leave **dry_run** checked, and run it. This validates the pubspec's changelog section and builds and verifies the signed APKs using the configured signing secrets; download the `android-dist` artifact from the run. No GitHub Release is created. It also works while `main` still has the version of the last release. Dispatch on another ref or with `dry_run` unchecked fails validation; publish by pushing a matching tag instead.

The previous sequential run took about 18 minutes. Rough, unmeasured estimates for the parallel critical path are 8–11 minutes cold and 3–8 minutes warm, plus runner scheduling and cache/artifact transfers. Individual ABI timings and cache effectiveness must be measured in Actions; 8–9 minutes cold is not guaranteed. See [CI](ci.md) for main-only cache warming.

## Verify, install and smoke test

Download the files from the public GitHub release ([ADR-038](adr/ADR-038-public-repository-and-release-distribution.md)):

```sh
gh release download v<MAJOR.MINOR.PATCH> -D <download-dir>
cd <download-dir>
shasum -a 256 -c SHA256SUMS.txt
for apk in *.apk; do apksigner verify --print-certs "$apk"; done
```

On Linux use `sha256sum -c SHA256SUMS.txt`. Compare every signer SHA-256 digest from `apksigner` with the independently obtained owner fingerprint `ANDROID_SIGNING_CERT_SHA256` (normalize case and remove colons). The checksum and signer must both match before distribution. The checksum alongside the APK detects corruption, not a malicious replacement of both files; obtain the expected signer fingerprint separately.

Install with `adb install -r relay-v<MAJOR.MINOR.PATCH>-android.apk`, or open the APK on Android and allow **Install unknown apps** for the opening app. An update requires the same signing key and a higher version code. Run [the phone test](qa/phone-test.md) on the published APK; sign-up, sign-in, send or receive failure blocks sharing. For different cities use the [remote friend guide](qa/remote-friend-test.md).

## Offer the update

Publishing a release tells nobody about it. The app offers what [`updates/android.json`](../updates/android.json) says, and that file changes only through a pull request (ADR-074 Decision 1).

**Not in use yet.** Updates in the app are not released before `dev.relay.app` is registered with the release key for Android developer verification (ADR-074 Decision 10), and nothing is offered before the signing secrets are behind the [approval](release-signing.md#4-one-time-move-existing-repository-secrets-into-the-environment) (Decision 8). Until then the file stays at `"offer": null`.

Once, the owner chooses **Settings → Pages → Source: GitHub Actions**. Then choose **Re-run all jobs** on the latest **Update Announcement** run, or wait for the next change of the file.

For each release:

1. Check that the phone test of the published APK passed, including the update of a phone that has real chats, and that the version works with every server version still supported. The offer also reaches people on servers that others run.
2. On a new branch from the latest `main`, let the script write the offer. It downloads the release, checks the files and fills in sizes and hashes. News is optional: at most two lines of 120 characters, plain text.

   ```sh
   git fetch origin main
   export ANDROID_HOME=<android-sdk>
   export ANDROID_SIGNING_CERT_SHA256=$(gh variable get ANDROID_SIGNING_CERT_SHA256)
   python3 .github/scripts/update_offer.py write <MAJOR.MINOR.PATCH> --news "First line" --news "Second line"
   ```

3. Open a pull request with that one file. The Governance check downloads the release again and compares size, SHA-256, signer, package name, build number and processor types. It refuses a build number lower than one offered before.
4. After the merge, **Update Announcement** compares the offer with everything `main` offered before and publishes the file. If a pull request with a higher build was merged in the meantime, it fails and publishes nothing; offer the higher version again, or nothing. Wait until it is green and open <https://linkmeaman.github.io/relay/updates/android.json>; the old text can stay visible for some minutes.

## Take an offer back

Run `python3 .github/scripts/update_offer.py withdraw`, merge that pull request and check the published file as above. Don't revert the pull request instead: that can bring back an older offer, which the check refuses.

Relay then offers the version to nobody new. A phone that has already downloaded it deletes the file at its next check, and doesn't install it once its last confirmation is older than 24 hours. A phone that has installed it keeps it and needs a fixed version with a higher build number.

## Rollback and hotfix

If a release is unsafe, [take the offer back](#take-an-offer-back) first if there is one, stop sharing and tell anyone who received it. In GitHub Releases open the release, select **Edit**, mark it pre-release if needed, and delete the affected assets; this cannot recall downloaded APKs. The workflow already publishes as a pre-release. Diagnose, merge a reviewed patch with a higher SemVer and a never-used higher build number, update the changelog, then tag, verify and smoke-test the new release. Android generally cannot install an older version over a newer one; do not advise uninstalling without understanding the potential loss of local data. Restore server state only using the project's verified recovery procedure.

## Upgrade the server from v0.2.0 to v0.3.0 (migrations 0009 to 0018)

1. Stop the server; chats can't be used meanwhile. Make a backup.
2. With the new version, run `cargo run --locked -p relay-server -- migrate`, using the same settings as the server. The database version is then `18`. Migration 0011 locks the users and messages tables while it checks every row. Migrations 0016 to 0018 also lock tables, among them the outbox and devices tables, while they add tables, columns and indexes. If another program still uses a table that one of these four needs, that migration gives up after waiting five seconds; the migrations before it stay done. Stop that program and run the command again.
3. Start the new server and leave the new settings off: `RELAY_CONTACT_STOPS`, `RELAY_MATCHING` and `RELAY_DELETION_ON_OWNER_ONLY_SERVER`.
4. When every server runs `v0.3.0`, update the apps and the terminal clients. The `v0.2.0` app still works with the new server; after the update, an older app can't open the chats saved on the phone.
5. After that, set `RELAY_CONTACT_STOPS=true` on every server and restart, so that people can block and report each other. Don't go back to an older server from then on: it doesn't know blocks. Nobody is told about new reports, so run `relay-server matching-reports` regularly; steps 1 and 3 of [handling reports](runbooks/matching-test-access.md) show how to read the list and mark a report as handled. They apply with Memes off as well.
6. Memes stays off in the released app. See [Memes test access](runbooks/matching-test-access.md) for the test app.
7. Account deletion is for testing on a private server that only its owner uses. Restoring a backup from before a deletion brings the account back; delete it again. See [account deletion](runbooks/account-deletion.md) before you switch it on.

Migration 0011 (ADR-062) allows an empty email and password for deleted accounts and an empty sender device for removed messages. An account that is already marked as deleted loses its email, password and username; its messages stay.

An older server still starts on this database, so check which version you start. Once an account was deleted with a version that offers deletion, go back only to a version that reads messages without a sender device, keeps blocks and refuses apps that can't remove a deleted person's messages: `v0.3.0` or newer. Otherwise keep the server closed.

## Upgrade from v0.3.0 to v0.4.0

1. From `v0.3.0`, no server update, migration, new setting or restart is needed. The [server](https://github.com/linkmeAman/relay/tree/v0.4.0/server/relay-server) and [protocol](https://github.com/linkmeAman/relay/tree/v0.4.0/crates/relay-protocol) code of `v0.4.0` are unchanged from `v0.3.0`; both use protocol version 1. The `v0.3.0` and `v0.4.0` servers work with both apps. The `v0.3.0` terminal client also works. The new cards are [ordinary text messages](adr/ADR-075-cards-from-readable-text-messages.md); older clients show the text and a technical line, without the card actions.
2. Publish and verify the new APK, then update the phones using the same signing key and a higher build number. Each phone upgrades its database from schema 9 to 11 on opening. Check a phone with existing chats using [Update from the version before](qa/phone-test.md#update-from-the-version-before) before sharing.
3. Do not go back to the `v0.3.0` app after it has opened the upgraded database. That app rejects a database newer than schema 9 and leaves it in place; it cannot open the saved chats. Android also generally refuses an older APK over a newer one. Do not uninstall to downgrade: that can remove local data.

## Upgrade from v0.4.0 to v0.4.1

The 0.4.1 app works with the v0.3.0 and v0.4.0 servers. Guest Campfire needs no server. The fix for a lost refresh reply needs the new server and also helps existing apps; ADR-081 has its limits.

To install the server fix, stop the old server, make a copy, run `cargo run --locked -p relay-server -- migrate` with the new server's settings, verify migration 0019 completed, then start the new server. Do not run old and new servers together. See [server copies and recovery](runbooks/server-backup-restore.md) and [ADR-081](adr/ADR-081-retryable-session-refresh.md).

If the upgrade fails, keep the server stopped and repair forward. To return to the old server, use only the complete safeguarded restore in the recovery runbook. It loses changes since the copy, ends sessions and invalidates passwords; reconcile deletion and Memes history before reopening. Never just put the old database back: that would revive removed devices and old passwords. Do not run the old program on the migrated database.

Publish and verify the APK, then install it over v0.4.0 with the same signing key and a higher build number. Test an existing account, chats, pending sends, drafts and Campfire progress before sharing. Both versions use account database schema 11; Android generally will not install an older APK over the new one. Do not uninstall to downgrade: local data can be lost.

## Upgrade from v0.4.1 to v0.4.2

The v0.4.2 app works with the v0.4.1 server and with the v0.3.0 and v0.4.0 servers. The app fixes do not require a server update; the changed connection handling does. The v0.4.1 app works with the new server, but a long queue of waiting messages may need several reconnects. Update apps before or with the server.

From v0.4.1 there is no new server migration, setting, protocol version or local database schema. To install the server change, replace and restart the server. To return to the v0.4.1 server, restart with its build. This does not undo migration 0019. If coming from v0.4.0 or earlier, read the earlier upgrade sections too, including the migration 0019 and rollback instructions above.

Publish and verify the APK, then install it over v0.4.1 with the same signing key and a higher build number. Both apps use account database schema 11. Android generally will not install an older APK over the new one; do not uninstall to downgrade because local data can be lost. If the app needs to be rolled back, follow [Rollback and hotfix](#rollback-and-hotfix).

## Account deletion job

The background job cleans up accounts with existing deletion jobs. Account deletion is for testing, only on a server that nobody but its owner uses; the [account deletion runbook](runbooks/account-deletion.md) has the limits.
Monitor `relay_deletion_open_jobs`, `relay_deletion_oldest_open_job_seconds`, and `relay_deletion_failed_batches_total`.
An open job older than 24 hours needs a look.
