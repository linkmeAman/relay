# Android release signing and distribution

Procedure for configuring Android release signing, cutting a signed release tag, and downloading and verifying the APKs built by [`.github/workflows/release-android.yml`](../.github/workflows/release-android.yml). For pipeline architecture, version rules, and security invariants, see [release.md](release.md) and [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md) (`SEC-023`, `SEC-032`, `CE-048`, `WF-035`).

## 1. One-time: create the upload keystore and configure GitHub

1. **Create and back up the upload keystore.** Choose a local path outside the repository (`<keystore-path>`) and an alias (`<key-alias>`):

   ```sh
   keytool -genkey -v -keystore <keystore-path> -keyalg RSA -keysize 2048 -validity 10000 -alias <key-alias>
   ```

   Keep an offline backup of `<keystore-path>` and its passwords. If the keystore is lost, future APKs cannot update existing installs on devices. Never commit `<keystore-path>` or `apps/mobile/android/key.properties` (`SEC-032`).

2. **Create the protected environment `release`.** Installed apps accept every file that has the right signature, so the signing secrets belong in a GitHub environment that needs the owner's approval for each run (ADR-074 Decision 8, `SEC-032`). In **Settings → Environments**, create `release`, or open it if it is there:
   - **Required reviewers:** yourself. Leave **Prevent self-review** off while you are the only maintainer, or nobody can approve your runs.
   - Switch off **Allow administrators to bypass configured protection rules**.
   - **Deployment branches and tags → Selected branches and tags:** the branch `main` (for the dry run) and the tag pattern `v*`.

   If the repository ever becomes private, GitHub may ignore these protection rules and the environment's secrets, depending on the plan. Check them again before the next release.

3. **Base64-encode the keystore and set the four secrets in that environment.** Never set them as repository secrets: any workflow on any branch of this repository can read those without approval. Run from the repository root (or pass `-R <owner>/<repo>` to `gh`).

   Base64-encode the keystore and upload `ANDROID_KEYSTORE_BASE64`:

   ```sh
   # macOS
   base64 -i <keystore-path> | gh secret set ANDROID_KEYSTORE_BASE64 --env release

   # Linux (GNU base64)
   base64 -w 0 <keystore-path> | gh secret set ANDROID_KEYSTORE_BASE64 --env release
   ```

   Set the remaining three secrets (`gh secret set` prompts interactively so secret values do not enter shell history):

   ```sh
   gh secret set ANDROID_KEYSTORE_PASSWORD --env release
   gh secret set ANDROID_KEY_PASSWORD --env release
   gh secret set ANDROID_KEY_ALIAS --env release
   ```

   Enter `<key-alias>` when prompted for `ANDROID_KEY_ALIAS`. The workflow decodes `ANDROID_KEYSTORE_BASE64` with `base64 -d` and writes `apps/mobile/android/key.properties` only for the duration of the build, removing both files in an `if: always()` cleanup step.

4. **Compute the SHA-256 certificate digest and set `ANDROID_SIGNING_CERT_SHA256`.** It is public, so it is a repository variable. The workflow compares `apksigner verify --print-certs` against `vars.ANDROID_SIGNING_CERT_SHA256`, which must be a 64-character lowercase hexadecimal digest with no colons:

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

3. **Watch the workflow and approve the signing:**

   ```sh
   gh run watch
   ```

   Select the **Android Release** workflow run for the pushed tag. With the protected environment, it waits at `build-apk`. Check that it is your own tag (or your own dry run on `main`), then choose **Review deployments → Approve**. Approve within a day: the libraries built before it are kept for one day only. After that, choose **Re-run all jobs**.

## 3. Download, verify, and share the APK

1. **Download the release assets and verify the SHA-256 checksum:**

   ```sh
   gh release download <tag> -D <download-dir>
   cd <download-dir> && shasum -a 256 -c SHA256SUMS.txt
   ```

   (On Linux, use `sha256sum -c SHA256SUMS.txt`.) The pre-release titled `Relay <tag>` holds the universal APK `relay-<tag>-android.apk`, one smaller APK per processor type (`relay-<tag>-android-<type>.apk`) and `SHA256SUMS.txt`.

2. **Share with development testers:**
   - Send `relay-<tag>-android.apk` and `SHA256SUMS.txt` directly, or the link to the public GitHub release. The checksum file also lists the APKs per processor type. Somebody who has only the universal APK checks it with `shasum -a 256 --ignore-missing -c SHA256SUMS.txt` (on Linux `sha256sum --ignore-missing -c SHA256SUMS.txt`), which skips the files that aren't there.
   - On Android, testers open the APK and allow **Install unknown apps** for the app used to open it when prompted.
   - Newer releases signed with the same upload keystore install directly over older builds.
   - Keep distribution within the development-testing limits in [ADR-033](adr/ADR-033-android-tls-roots-and-release-pipeline.md#decision-point-d1-owner-must-choose-before-the-first-tester-gets-an-apk) decision D1; release APKs require an `https://` server with valid TLS certificates (`SEC-023`, `CE-048`).

## 4. One-time: move existing repository secrets into the environment

Only for a repository that still has the four signing secrets as repository secrets. The signing job already names the environment `release`. If it doesn't exist, GitHub creates it at the first run without any protection; the job then still reads the repository secrets and runs without asking, as before. So nothing breaks before these steps, but nothing is protected either. Finish them before the first update is offered in the app (ADR-074 Decision 8).

Do the steps in this order. GitHub never shows a secret again, so have the offline backup of the keystore and its passwords ready.

1. Do steps 2 and 3 of [section 1](#1-one-time-create-the-upload-keystore-and-configure-github) with the keystore you already have. Don't create a new one. An environment secret wins over a repository secret with the same name.
2. Delete the repository secrets:

   ```sh
   for name in ANDROID_KEYSTORE_BASE64 ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_PASSWORD ANDROID_KEY_ALIAS; do
     gh secret delete "$name"
   done
   ```

3. Start a [dry run](release.md#rehearse-without-publishing). It must wait at `build-apk`, and pass after your approval. If it can't read a secret or the signer is wrong, set that secret in the environment again.
