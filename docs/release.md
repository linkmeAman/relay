# Android release procedure

This procedure follows [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md), [ADR-037](adr/ADR-037-changelog-release-notes.md), [ADR-039](adr/ADR-039-parallel-android-release.md), WF-035, SEC-023, SEC-032 and CE-048. The owner controls release signing and gate sign-off. For keystore creation, offline backup, and configuration of `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_PASSWORD`, `ANDROID_KEY_ALIAS` and repository variable `ANDROID_SIGNING_CERT_SHA256`, see [release signing](release-signing.md).

## Version and pre-release checklist

Use SemVer `MAJOR.MINOR.PATCH` for the version name and a monotonically increasing Android build number in `apps/mobile/pubspec.yaml` (`version: MAJOR.MINOR.PATCH+BUILD`). Increase both for each release; never reuse a build number and keep it below 1000 (ADR-033).

- [ ] Confirm the latest `main` and its required checks are green. Merge a reviewed version-bump PR if needed; `0.1.1+2` is already set for the next release.
- [ ] In the version-bump PR, update the required matching section in [CHANGELOG.md](../CHANGELOG.md) and change `## [X.Y.Z] - Unreleased` to `## [X.Y.Z] - YYYY-MM-DD` on release day. The section becomes the release notes (ADR-037).
- [ ] Decide the default server: the current workflow passes no `RELAY_DEFAULT_SERVER_URL`, so it is empty and each tester enters an HTTPS URL. A baked-in URL requires a separately reviewed workflow change; a quick tunnel URL changes at restart.
- [ ] Complete the applicable gate evidence and owner sign-off. Before hand-sharing to at most five named development testers on the owner's dev server, ADR-033 D1 requires the owner to record the chosen development-testing reasoning in `docs/gates/G2.md`. This does not grant G7 tester deployment clearance (REL-001).
- [ ] Prepare two phones and the [phone smoke test](qa/phone-test.md); run the post-release test below before sharing with a friend.

## Tag and build

After the PR is merged, from a repository checkout:

```sh
git fetch origin main
git tag v<MAJOR.MINOR.PATCH> origin/main
git push origin v<MAJOR.MINOR.PATCH>
gh run watch
```

Use the exact pubspec version name, including any pre-release suffix; select **Android Release**. For the next release use `v0.1.1`, not the already existing `v0.1.0` tag. Do not move or reuse a tag.

The [workflow](../.github/workflows/release-android.yml) validates main ancestry, the matching pubspec version and the non-empty changelog section first. Three release-profile Rust ABI builds run in parallel with Flutter analysis and tests, including Linux goldens. After the native builds, the APK job clears `jniLibs`, assembles exactly those three libraries, signs the universal APK, verifies its signer and produces the existing APK and `SHA256SUMS.txt`. It removes signing files even on failure. Publication waits for both the APK and Flutter checks and uses the validated notes with `gh release create --verify-tag --notes-file ... --prerelease`. A debug-signed APK fails the signer check.

## Rehearse without publishing

In GitHub, open **Actions → Android Release → Run workflow**, select **main**, leave **dry_run** checked, and run it. This validates the pubspec's changelog section and builds and verifies a signed APK using the configured signing secrets; download the `android-dist` artifact from the run. No GitHub Release is created. Dispatch on another ref or with `dry_run` unchecked fails validation; publish by pushing a matching tag instead.

The previous sequential run took about 18 minutes. Rough, unmeasured estimates for the parallel critical path are 8–11 minutes cold and 3–8 minutes warm, plus runner scheduling and cache/artifact transfers. Individual ABI timings and cache effectiveness must be measured in Actions; 8–9 minutes cold is not guaranteed. See [CI](ci.md) for main-only cache warming.

## Verify, install and smoke test

Download both assets from the public GitHub release ([ADR-038](adr/ADR-038-public-repository-and-release-distribution.md)):

```sh
gh release download v<MAJOR.MINOR.PATCH> -D <download-dir>
cd <download-dir>
shasum -a 256 -c SHA256SUMS.txt
apksigner verify --print-certs relay-v<MAJOR.MINOR.PATCH>-android.apk
```

On Linux use `sha256sum -c SHA256SUMS.txt`. Compare every signer SHA-256 digest from `apksigner` with the independently obtained owner fingerprint `ANDROID_SIGNING_CERT_SHA256` (normalize case and remove colons). The checksum and signer must both match before distribution. The checksum alongside the APK detects corruption, not a malicious replacement of both files; obtain the expected signer fingerprint separately.

Install with `adb install -r relay-v<MAJOR.MINOR.PATCH>-android.apk`, or open the APK on Android and allow **Install unknown apps** for the opening app. An update requires the same signing key and a higher version code. Run [the phone test](qa/phone-test.md) on the published APK; sign-up, sign-in, send or receive failure blocks sharing. For different cities use the [remote friend guide](qa/remote-friend-test.md).

## Rollback and hotfix

If a release is unsafe, stop sharing and tell anyone who received it. In GitHub Releases open the release, select **Edit**, mark it pre-release if needed, and delete the affected assets; this cannot recall downloaded APKs. The workflow already publishes as a pre-release. Diagnose, merge a reviewed patch with a higher SemVer and a never-used higher build number, update the changelog, then tag, verify and smoke-test the new release. Android generally cannot install an older version over a newer one; do not advise uninstalling without understanding the potential loss of local data. Restore server state only using the project's verified recovery procedure.
