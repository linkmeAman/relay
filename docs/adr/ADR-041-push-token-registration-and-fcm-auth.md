# ADR-041: Current-device push registration and FCM delivery

- **Status:** Accepted (owner, 2026-12-28); partially superseded by [ADR-077](ADR-077-reminders-with-phone-alarms.md) (a first reminder asks for the notification permission, also on a server without push)
- **Date:** 2026-12-28
- **Deciders:** project owner

## Context

[ADR-011](ADR-011-push-notifications-for-background-delivery.md) selects FCM and APNs, treats push as a hint, and requires sync and removal of invalid addresses. [ADR-059](ADR-059-durable-handover-of-push-jobs.md) defines durable per-device attempts; provider acceptance does not prove delivery.

Relay needs Android registration and server authentication. In the phone lab, FCM registration tokens worked; registration using a Firebase installation ID failed on that phone and project. The cause was not established.

## Decision

Use FCM registration tokens for Android and FCM HTTP v1 for server delivery.

### Registration

- Use the token API in Google’s native Android Firebase Cloud Messaging library, `firebase-messaging`. It worked in the phone lab and lets Kotlin handle background alerts.
- Switch off everything else Google offers in that library: no Analytics library, no automatic registration at the first start, no export of delivery data. Google learns the token, the time and the size of each push and that this phone uses Relay, and nothing from chats.
- Use a typed address contract so a later provider migration can be explicit. Google now [deprecates registration tokens in favour of installation IDs](https://firebase.google.com/docs/cloud-messaging/android/client); revisit and test migration before Google removes token support. Do not use both registration APIs together.
- The signed-in phone sends `PUT /v1/devices/current/push-address` with `provider`, `type` and `address`: initially `fcm`, `token` and the opaque registration token. Identity and device come from the authenticated session, so a caller cannot select another device.
- Three explicit nulls clear the address. Reject missing fields, mixed nulls, unknown fields, unsupported combinations and addresses outside 1–4096 UTF-8 bytes. Limit the body to 8 KiB; return `204` without echoing the address.
- Register after sign-in and when a token changes. At app start and resume, renew if the last successful upload is at least seven days old. This repairs stale registrations without an upload on every opening.
- Register only while app notifications are allowed and at least one Relay channel is on. Clear when app permission is withdrawn or all Relay channels are off; register again when allowed. Clear on online sign-out and device revocation. After offline sign-out, retry Google token deletion without retaining session credentials; the phone checks its current identity before showing an alert.
- On reinstall, obtain and upload the current token after sign-in. A new token replaces the old one; stale registrations older than 270 days are removed. Account deletion (ADR-062) removes the device and with it the registration.
- Store the address, type, provider, registration time and generation on the device. Use a fixed-size digest for provider/address uniqueness, compare the full address on a digest match, and reject a collision. This accommodates the full address length without indexing it directly. Never log the address or digest.
- One provider/address pair belongs to at most one device. Transfer ownership atomically; increment the generation on change or removal, but only renew the timestamp for an unchanged address. Limit non-clear registrations, including takeovers, to ten per device per hour; clearing is exempt. The limit is process-local, as with the existing limiter.
- Serialize registration with session invalidation, locking the device before the session. A delayed invalid-address response clears only the address and generation attempted. Waiting attempts are not cancelled: ADR-059 checks eligibility before sending.

### Payload and Android alerts

- Send a data-only push containing identifiers and numbers, never message text or names (`SEC-001`). The phone syncs with Relay because push is only a hint.
- Show a generic **“New message”** alert promptly. The intended later preview fetch is performed by the phone, not supplied to Google; if it fails, the generic alert remains. A preview mechanism and any departure from ADR-011’s generic-alert decision require their own accepted decision before implementation.
- On Android 13 and later, explain and request notification permission after the first sent message or opened chat, not at first launch. After refusal, show the disabled state in settings without repeatedly prompting.
- Use separate Android channels for messages, account and security, and invitations. This lets people control each kind independently. Do not show a system alert while the app is visible with that chat open.
- Every alert uses a one-colour Relay small icon designed for 24 dp and tinted with the brand colour. A richer sender alert uses the sender’s letter circle as its large image; the generic alert has none. Test the release resource after shrinking and its appearance in the status bar, panel and lock screen in light and dark themes.
- Taps carry IDs only and check sign-in first. A message opens its chat; a multi-chat summary opens Chats; an unknown or inaccessible chat opens Chats with a short note. Signed-out users go to Sign in. Introduction, mutual-acceptance, new-sign-in, update and test alerts lead respectively to Introduction when Memes is on, the new chat, You > Devices, Settings > Updates and notification help, when those alert kinds exist.

### Provider and builds

- Use a dedicated least-privilege Google service account. Keep its key file in deployment secret storage, outside the repository and mobile app. Use `jsonwebtoken` for the RS256 service-account assertion and the existing HTTP client for OAuth and FCM; coordinate refresh and cache short-lived access tokens only in server memory. A standard library owns JWT encoding rather than Relay assembling it.
- Before pinning, review the resolved library, backend and transitive licences, advisories, maintenance and supported targets; measure incremental build and binary size. These checks are not yet complete.
- Without a configured key, push is off. New jobs settle as `not_configured` and waiting attempts remain unsent under ADR-059. Credential or provider failures are not reported as delivery; do not log credentials or provider response bodies.
- Alerts work only with a server that holds the key for this Firebase project. The sign-in answer says whether the server can send alerts; if not, the app asks for no permission, registers nothing and says in settings that this server has no notifications.
- The Firebase values of the app come from build settings, not from a file in the repository. They are not secret, but the key is limited to Relay's package names and signing keys.
- Enable push in Relay and Relay Taste when their Firebase configuration is supplied. Local builds without configuration still build and run with push off. Register both Android package names, `dev.relay.app` and `dev.relay.app.taste`, as separate apps in the same Firebase project so each gets matching configuration. No second Firebase project is needed.

### Release evidence

The lab passed open and unlocked-background tests on one phone, but did not establish reliability while locked, in deep sleep, with battery saver, after restart or after force-stop. The preview fetch was not a real internet fetch.

Before release, test the real app on physical devices in those states, including an unplugged locked hour and deep sleep. Record sent, received and displayed counts and latency, check the visible alert and tap, and test a real preview failure. Set pass criteria before the run and keep acceptance by Google separate from phone receipt and display. Before first unlock after restart, Relay code shows nothing.

## Consequences

- **Positive:** Registration is tied to the authenticated device; Google receives no message content; a failed preview leaves a useful generic alert.
- **Negative:** People on servers run by others get no alerts, unless a relay for them is decided later. Phones without Google services get none either. Tokens are deprecated, local limits reset with the process, and background delivery remains dependent on Android and device conditions. Offline sign-out and requests already accepted by Google leave a race window.

## Alternatives considered

- **Firebase installation IDs:** Preferred by Google, but registration failed in the lab; revisit after the failure is understood and migration is tested.
- **Google-rendered notification payloads:** Less control over account checks and open-chat suppression; use app-rendered data messages.
- **Direct signing primitives or managed identity:** Direct primitives require more JWT protocol work; revisit managed identity when hosting supports it.

## Revisit when

Google changes or removes token support; installation-ID registration works on the target devices; hosting permits managed identity; dependency review fails; APNs is designed; or release testing exposes unacceptable delivery or alert behaviour.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-011`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-029`)
- `docs/governance/13_workflow.md` (`WF-018`, `WF-019`)
- ADR-011, ADR-013, ADR-059
