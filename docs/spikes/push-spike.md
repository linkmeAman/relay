# Push spike — FCM + APNs to a real device (REL-011)

## Goal
Register an FCM token and an APNs token with a throwaway test server and
deliver one notification to a real device (doc 01 §4 Week 3,
`prj-docs/01_project_plan.md:94-100`). Generic push content only — never
message text in payloads (doc 01 §2 MVP scope).

## Exit criteria (REL-011, `docs/governance/12_release_gates.md:105`)
- FCM token registered with test server; delivery to a real Android device.
- APNs token registered with test server; delivery to a real iOS device.
- Written spike notes linked in `docs/gates/G1.md`.

## Hypotheses
1. APNs auth key (`.p8`) + provisioning profile permit device token receipt
   (verify: Apple portal steps, key format).
2. Firebase project + `google-services.json` permit token receipt on Android
   (verify: console flow, file names).
3. A throwaway server can call both push APIs and report delivery.

## Procedure
1. Owner creates Apple Developer account, APNs auth key, app bundle ID
   (verify: exact portal flow).
2. Owner creates Firebase project, FCM credentials, Android app registration
   (verify: console flow; never commit credentials — SEC-001).
3. Agent runs throwaway server: `POST /register` (token + platform),
   `POST /send` (FCM HTTP v1 / APNs HTTP/2) (verify: endpoint versions).
4. Install debug app on physical devices; register tokens; send one
   notification per platform; record delivery time + device ID.
5. Assert no message text in payloads.

## Owner-only steps
- Physical Android + iOS devices (simulators may not receive APNs/FCM —
  verify).
- Apple Developer account + APNs key; Google/Firebase project + FCM project
  number; credentials in env vars / secret store, never in the repo (SEC-001).

## Risks and fallbacks
- Risk: APNs provisioning takes days. Fallback: sandbox push first, real-device
  proof follows inside the time box; gate G1 stays blocked until done.
- Risk: FCM invalid on emulators. Fallback: physical device only.
- Risk: credential leak. Fallback: rotate immediately; never repo-stored
  (SEC-001).

## Time box
6 hours total. Stop at 6h; DEC-020 re-plan if push is undeliverable.

## verify marks
APNs key format, FCM API endpoint/version, server framework — mark `verify`,
never invent.

Notes template: see `docs/spikes/README.md` §Notes template (DEC-018).