# Changelog

All notable changes are documented here in [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.

## [Unreleased]

### Added
- CLI message receipt statuses and confirmed read command.

### Fixed
- Local chat operations no longer wait for unrelated authenticated requests.
- Android secure-storage read errors now show a retryable error instead of deleting stored keys or signing you out.
- Android backup and device transfer are disabled so restored devices don't inherit unusable encrypted storage.

## [0.1.1] - 2026-12-11

### Added
- One-to-one chats, exact username lookup, message sync and encrypted local storage.
- Email verification and password recovery using six-digit codes, with resend.
- Refreshed Android interface, dark mode, settings and device management.
- HTTPS-only signed Android builds with a configurable server and safe startup.

### Fixed
- Startup retry errors, server switching hangs and message resend after reconnect.
- Release signer verification and first-open encrypted storage initialization.

### Known limitations
- No push notifications; keep the app open and connected to receive messages.
- Reconnection after going offline or changing networks can stall (ADR-036 proposed).
- Android backup may restore an unusable encrypted database key or secure storage.
- v0.1.0 was tagged, but its release was never published.
