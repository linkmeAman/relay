# Android release signing and distribution

Procedure for configuring Android release signing, cutting a signed release tag, and downloading and verifying the APK built by [`.github/workflows/release-android.yml`](../.github/workflows/release-android.yml). For pipeline architecture, version rules, and security invariants, see [release.md](release.md) and [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md) (`SEC-023`, `SEC-032`, `CE-048`, `WF-035`).

## 1. One-time: create the upload keystore and configure GitHub

1. **Create and back up the upload keystore.** Choose a local path outside the repository (`<keystore-path>`) and an alias (`<key-alias>`):

   ```sh
   keytool -genkey -v -keystore <keystore-path> -keyalg RSA -keysize 2048 -validity 10000 -alias <key-alias>
   ```

   Keep an offline backup of `<keystore-path>` and its passwords. If the keystore is lost, future APKs cannot update existing installs on devices. Never commit `<keystore-path>` or `apps/mobile/android/key.properties` (`SEC-032`).

2. **Base64-encode the keystore and set the four repository secrets.** Run from the repository root (or pass `-R <owner>/<repo>` to `gh`).

   Base64-encode the keystore and upload `ANDROID_KEYSTORE_BASE64`:

   ```sh
   # macOS
   base64 -i <keystore-path> | gh secret set ANDROID_KEYSTORE_BASE64

   # Linux (GNU base64)
   base64 -w 0 <keystore-path> | gh secret set ANDROID_KEYSTORE_BASE64
   ```

   Set the remaining three secrets (`gh secret set` prompts interactively so secret values do not enter shell history):

   ```sh
   gh secret set ANDROID_KEYSTORE_PASSWORD
   gh secret set ANDROID_KEY_PASSWORD
   gh secret set ANDROID_KEY_ALIAS
   ```

   Enter `<key-alias>` when prompted for `ANDROID_KEY_ALIAS`. The workflow decodes `ANDROID_KEYSTORE_BASE64` with `base64 -d` and writes `apps/mobile/android/key.properties` only for the duration of the build, removing both files in an `if: always()` cleanup step.

3. **Compute the SHA-256 certificate digest and set `ANDROID_SIGNING_CERT_SHA256`.** The workflow compares `apksigner verify --print-certs` against `vars.ANDROID_SIGNING_CERT_SHA256`, which must be a 64-character lowercase hexadecimal digest with no colons:

   ```sh
   FP=$(keytool -list -v -keystore <keystore-path> -alias <key-alias> | awk '/SHA256:/{print $2}' | tr -d ':' | tr 'A-F' 'a-f')
   printf '%s\n' "$FP"
   gh variable set ANDROID_SIGNING_CERT_SHA256 --body "$FP"
   ```

   Confirm `printf '%s\n' "$FP"` prints 64 lowercase hex characters with no colons before or after setting the variable.

## 2. Tag and cut a release

1. **Verify `apps/mobile/pubspec.yaml` on `main`.** The `version:` line uses `<MAJOR>.<MINOR>.<PATCH>+<BUILD>` (for example `0.1.0+1`, with `<BUILD>` increasing on each release and staying below `1000`). The workflow verifies both that the tagged commit is an ancestor of `origin/main` (`git merge-base --is-ancestor HEAD origin/main`) and that the tag matches `v` plus the version without `+<BUILD>` (`v${version%+*}`, matching `v[0-9]+.[0-9]+.[0-9]+` or `v[0-9]+.[0-9]+.[0-9]+-*`).

2. **Tag the integrated commit on `main` and push the tag:**

   ```sh
   git fetch origin main
   git tag v<MAJOR.MINOR.PATCH> origin/main
   git push origin v<MAJOR.MINOR.PATCH>
   ```

   (For a SemVer pre-release matching `apps/mobile/pubspec.yaml`, use `v<MAJOR.MINOR.PATCH>-<PRERELEASE>`.)

3. **Watch the workflow:**

   ```sh
   gh run watch
   ```

   Select the **Android Release** workflow run for the pushed tag.

## 3. Download, verify, and share the APK

1. **Download the release assets and verify the SHA-256 checksum:**

   ```sh
   gh release download <tag> -D <download-dir>
   cd <download-dir> && shasum -a 256 -c SHA256SUMS.txt
   ```

   (On Linux, use `sha256sum -c SHA256SUMS.txt`.) Both `relay-<tag>-android.apk` and `SHA256SUMS.txt` are published on the repository's private pre-release titled `Relay <tag>`.

2. **Share with development testers:**
   - Send `relay-<tag>-android.apk` and `SHA256SUMS.txt` directly (only repository collaborators can download assets from the private GitHub release).
   - On Android, testers open the APK and allow **Install unknown apps** for the app used to open it when prompted.
   - Newer releases signed with the same upload keystore install directly over older builds.
   - Keep distribution within the development-testing limits in [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md#decision-point-d1-owner-must-choose-before-the-first-tester-gets-an-apk) decision D1; release APKs require an `https://` server with valid TLS certificates (`SEC-023`, `CE-048`).
