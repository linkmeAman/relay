# Building Relay and Relay Taste (Android)

Relay builds two Android apps from the same source tree (ADR-067, ADR-069):

- **Relay** (`dev.relay.app`, label `Relay`): the default app, with Memes compiled out (`RELAY_TASTE` off).
- **Relay Taste** (`dev.relay.app.taste`, label `Relay Taste`): the separate test app that installs beside Relay for named testers (`RELAY_TASTE=true`).

## Prerequisites

Compile `relay-bridge` for the Android ABIs before building an APK:

```sh
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -o apps/mobile/android/app/src/main/jniLibs build -p relay-bridge --release --locked
```

For a single-device debug or local test build on an arm64 phone, `-t arm64-v8a` is enough.

## 1. Relay (default)

From `apps/mobile`:

```sh
flutter build apk --release
```

Without `RELAY_TASTE` the application ID is `dev.relay.app` and the launcher label is `Relay`.

## 2. Relay Taste (named-tester build)

From `apps/mobile`:

```sh
flutter build apk --release --dart-define=RELAY_TASTE=true
```

The Android build reads this one switch and gives the app its own application ID and label, in debug, profile and release builds, for `flutter run` too. A build with Memes therefore never carries the identity of Relay, and the other way round. iOS has no separate test app, so the switch has no effect there. The release workflow never sets it; `.github/scripts/test_release_workflow.py` checks that.
