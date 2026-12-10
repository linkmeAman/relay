# Android releases

The **Android Release** workflow builds signed universal APKs for version tags
(`vMAJOR.MINOR.PATCH`, optionally with a SemVer pre-release suffix). It uses the
mobile CI toolchain pins, verifies that the tagged commit is on `main`, and
requires the tag to match `apps/mobile/pubspec.yaml` without its build number.
See [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md), WF-035,
SEC-023, SEC-032 and CE-048.

Before the first release, the owner completes the signing setup in the external
[owner RUNBOOK, sections 2–4](../../relay-captain/freemilk/v2/RUNBOOK.md#2-one-time-create-the-signing-key-and-github-secrets-before-the-first-release):
create and back up the signing key, configure the repository secrets
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_PASSWORD`,
`ANDROID_KEY_ALIAS`, and set `vars.ANDROID_SIGNING_CERT_SHA256` to the certificate's
lowercase SHA-256 hex digest without colons. The owner also handles downloading
and sharing assets and the development-testing limits in ADR-033 decision D1.

For each release, bump the app's SemVer and increment the build number in
`apps/mobile/pubspec.yaml`. The build number must increase and remain below 1000.
The initial version is `0.1.0+1`. After review and integration into `main`, the
owner (or an explicitly authorised captain) tags the integrated commit:

```sh
git tag v0.1.0
git push origin v0.1.0
```

The workflow deletes stale native libraries and builds Rust with `--release
--locked` for arm64-v8a, armeabi-v7a and x86_64. It fetches locked Flutter packages,
runs analysis and all tests including Linux goldens, then builds a release APK
with `RELAY_VERSION` set to the tag without its leading `v`. Release builds must
use HTTPS with certificate validation enabled; a debug-profile Rust library or
plaintext server must never be distributed.

Signing files exist only for the build and are cleaned up even on failure. A
missing signing configuration falls back to the debug key for local builds;
publishing requires the APK signer to match the owner's configured fingerprint.
Do not distribute local debug-signed APKs. Per SEC-045, obfuscation and separate
debug symbols are deferred here: ADR-033 specifies a plain release APK and no
symbol-retention process yet.

The private repository's **Releases** page receives a pre-release containing
`relay-v0.1.0-android.apk` and `SHA256SUMS.txt` (with the selected version).
After downloading both into the same directory, verify them with
`shasum -a 256 -c SHA256SUMS.txt`. Only repository collaborators can download the
assets; the owner shares them directly with development testers.

Generated notes retain GitHub's default format. GitHub's release configuration
groups by PR labels rather than title prefixes, so `feat`/`fix` title grouping
would require an additional labelling process outside this phase.
