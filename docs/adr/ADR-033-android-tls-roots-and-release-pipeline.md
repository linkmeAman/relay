# ADR-033: Android TLS Roots, Safe Startup, and Signed GitHub Releases

- **Status:** Accepted (owner, 2026-12-09)
- **Date:** 2026-12-09
- **Deciders:** project owner

## Context

- **No HTTPS on Android yet.** HTTP in `relay-network` uses `reqwest` 0.13 with `rustls-no-provider`. reqwest then verifies with `rustls-platform-verifier`, which on Android needs a JNI init call and a Gradle artifact. Neither exists. All testing so far used plain `http` in debug builds, so HTTPS on Android has never run. WebSockets (`tokio-tungstenite`) already use bundled `webpki-roots`.
- **Release builds can't start.** They reject non-`https` servers (`crates/relay-core/src/runtime.rs:105`, `relay-network/src/ws/client.rs:430`; SEC-023, CE-048, neither waivable per REL-042). The app's default server is `http://127.0.0.1:8080`, and `main()` does not catch the start error, so a fresh release install crashes.
- **No release pipeline.** There is no keystore and no release workflow. Release builds are signed with the debug key.
- **Wrong Rust build profile.** `scripts/mobile-android.sh` builds the Rust library in the **debug** profile, so a Flutter `--release` APK built from it would accept `http`.
- **Private repo.** Release assets are visible only to collaborators.

## Decision

1. **TLS roots:**
   - HTTP uses **bundled Mozilla roots (`webpki-roots`)**, the same as WebSockets. `relay-network` builds one `rustls::ClientConfig` (the ring provider, as required by CONTEXT §12) with `webpki_roots::TLS_SERVER_ROOTS` and passes it to reqwest through `ClientBuilder::use_preconfigured_tls`.
   - Certificate validation stays on. Nothing may disable it.
   - `rustls-platform-verifier` is no longer reached on any platform. If it stays in the dependency graph, that is acceptable; removing it is optional.
   - A **mandatory** negative test proves that an `https://` request to a local test server with a self-signed certificate **fails** validation. The test generates its key and certificate **at runtime** with `rcgen`, added as a `[dev-dependencies]`-only crate (test-only; vetted with `cargo deny`), so no private-key file is ever committed. A manual P0 check proves that a release-profile Android build reaches a real `https://*.trycloudflare.com` server.
2. **Safe startup:**
   - The app has **no hard-coded server URL in release builds**. Debug builds keep `http://127.0.0.1:8080` as the default.
   - `main()` never crashes on engine start. An invalid or missing server URL routes to Welcome with the Server sheet required before sign-up or sign-in (see `design/13`).
   - A build-time `--dart-define=RELAY_DEFAULT_SERVER_URL=https://…` may set a release default (empty by default).
3. **Release workflow** `.github/workflows/release-android.yml`:
   - Triggered by tags `v[0-9]+.[0-9]+.[0-9]+` and `v[0-9]+.[0-9]+.[0-9]+-*`.
   - Runs on `ubuntu-24.04` with the toolchain pins from mobile CI.
   - Asserts that the tag commit is on `main` and that the tag equals `v` + the pubspec SemVer (WF-035).
   - Deletes `jniLibs/` and runs `cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 … build -p relay-bridge --release --locked`.
   - Runs `flutter analyze` and `flutter test`.
   - Materialises `key.properties` from secrets without echoing them, then runs `flutter build apk --release --dart-define=RELAY_VERSION=<tag>`.
   - Verifies the signer certificate SHA-256 against the repo variable `ANDROID_SIGNING_CERT_SHA256` with `apksigner`.
   - Uploads `relay-<tag>-android.apk` and `SHA256SUMS.txt` with `gh release create --verify-tag --generate-notes --prerelease`.
   - Deletes the keystore files in an `if: always()` step.
4. **Signing:**
   - `android/app/build.gradle.kts` reads `android/key.properties` when it exists and otherwise falls back to the debug key, so local `--release` runs keep working. The CI signer check prevents publishing a debug-signed APK.
   - Secrets: `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_PASSWORD`, `ANDROID_KEY_ALIAS`. Variable: `ANDROID_SIGNING_CERT_SHA256`.
   - **The owner** creates the keystore and sets these (WF-034, SEC-032), and keeps an offline backup.
5. **Versioning:**
   - `apps/mobile/pubspec.yaml` moves to `0.1.0+1`. The first tag is `v0.1.0`.
   - Each release bumps the SemVer and the build number. The build number must keep increasing and stay below 1000.
6. **Distribution:**
   - Releases are pre-releases in the private repo.
   - The owner downloads the APK and shares it with testers directly, together with `SHA256SUMS.txt`.
   - Testers reach the owner's server only over HTTPS (Cloudflare quick tunnel, `RUNBOOK.md`).
   - No `http` build is ever distributed.
7. **iOS:** out of scope until the iOS app links the Rust library and an Apple Developer account exists.

### Decision point D1 (owner must choose before the first tester gets an APK)

REL-001 requires every MUST rule up to G7 to be satisfied "before any tester or production deployment". The project is at G2.

- **Option A:** Hand-shared pre-release APKs to at most 5 named people who use the owner's own dev server through a temporary tunnel count as **development testing**, not a G7 tester deployment. The owner records this reasoning in `docs/gates/G2.md`.
- **Option B:** No APK leaves the owner's devices until G7. The pipeline is still built and used for the owner's own phone.

Owner's choice: `A`

## Consequences

- **Positive:**
  - HTTPS works on Android with no JNI or Gradle glue, and HTTP and WS share the same trust store.
  - Releases are reproducible, signed and checksummed.
  - Debug Rust can never be shipped.
  - Release builds no longer crash on first launch.
- **Negative:**
  - Bundled roots don't include user-installed or enterprise CAs (acceptable; Android ignores user CAs by default anyway).
  - Roots update only with `webpki-roots` crate releases.
  - The owner must look after the keystore: losing it means testers must uninstall to update.
  - A universal APK is large, roughly three Rust `.so` files.
  - Each release costs about 15–25 minutes of Linux Actions time.

## Alternatives considered

- **Initialise `rustls-platform-verifier` on Android:** platform trust store, but it needs JNI init from Kotlin, a local Maven artifact matched to `Cargo.lock`, and R8 keep rules. That is more moving parts and fragile on updates.
- **An http "preview" channel:** violates SEC-023 and CE-048, and the waiver is prohibited (REL-042).
- **Google Play internal testing:** good distribution, but it costs $25 and needs AAB and a Play Console. Revisit at G7.
- **Making the repo public, or a public binaries repo:** exposes source or binaries. The owner chose direct sharing.

## Revisit when

- G4 hosting exists (a stable https domain; set `RELAY_DEFAULT_SERVER_URL` in releases).
- G7 tester release (Play internal testing, AAB).
- iOS distribution.
- Certificate pinning is required.

## Related rules

- `docs/governance/09_security_privacy.md` (`SEC-023`, `SEC-032`), `docs/governance/06_client_engine.md` (`CE-048`)
- `docs/governance/12_release_gates.md` (`REL-001`, `REL-003`, `REL-042`)
- `docs/governance/13_workflow.md` (`WF-022`, `WF-023`, `WF-024`, `WF-034`, `WF-035`)

## Amendment 1 (Accepted by owner, 2026-12-10): startup failures other than the server URL

The existing safe-startup behavior remains unchanged for an empty, invalid, or
refused server URL: the engine stays unstarted and the Welcome / Server-sheet
flow asks the user for a server.

Any other bootstrap failure, including bridge initialization, secure-storage
reads, or engine start errors other than a refused URL, propagates out of
`bootstrap()`. `main()` catches the failure and shows a startup error screen
instead of crashing or entering the no-server flow. The screen offers a retry
that reruns bootstrap and opens the normal app on success. Diagnostics record
only the error code or type, in accordance with `SEC-001`.

## Amendment 2 (Proposed): public repository

**Context:** The owner made the repository public on 2026-12-11. Source,
history and release assets are world-readable.

**Decision (owner acceptance required):** Release APKs remain GitHub
**pre-releases** and are publicly downloadable. The build has no default server
URL (`RELAY_DEFAULT_SERVER_URL` is empty), so a downloaded APK can reach the
owner's server only if the owner shares its URL. The D1 limit of at most five
named development testers is enforced by sharing the server URL, not the APK.
Never post the tunnel URL, test accounts or test results in issues or pull
requests. Verify the signer fingerprint through a separate trusted channel.

**Consequences:** Anyone can inspect the source and APKs. No secrets are
committed: a history scan on 2026-12-11 found only test or placeholder values.
Commit author emails in the history are public.

Once accepted, this amendment supersedes the private-repository context, the
private-release and direct-sharing distribution statements, and the rejected
public-repository alternative above only for visibility and distribution.
Everything else in ADR-033 stands.
