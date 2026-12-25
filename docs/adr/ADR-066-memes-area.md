# ADR-066: The Memes Area in the App

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

Memes is optional, but needs a place people can find without changing ordinary chat. ADR-030 sets the existing feature layout and ADR-067 sets navigation when the feature is enabled.

## Decision

**Place.** Add a `taste` feature folder under `apps/mobile/lib/features/` for opt-in, deck, taste management, introductions and matches. It uses existing shared UI, services and the Rust client bridge without cross-feature imports. The first code pull request adds `taste` to the folder list in UIA-002. Memes is its own place in ADR-067's bar, not a row in You; Chats remains home. Ordinary matched chats use the existing chat flow, with match details refreshed separately. Friends compare, if its independent test passes, starts from the existing chat menu and uses the same adult gate.

**Switches.** A compile-time build switch defaults off and works with the server status switch. With the build switch on, the three-place bar remains available regardless of server status, shown on each place’s first screen and hidden on deeper screens as in ADR-067. If the server switch is off, status fails or an older server returns 404, Memes shows a short not-available page; all other Memes pages and deep links lead there, and no Memes data is loaded. With the build switch off, there is no bar or Memes route and ADR-030's single stack remains in force. Ordinary chat and safety remain available in disabled builds. Follow Baton tokens, accessible descriptions, equal swipe buttons, reduced motion and 200% text support.

**Pictures.** Use only owned, commissioned or checked CC0 pictures with picture and caption rights recorded; no user uploads or faces. A card appears only once image and written description are ready. In the Rust client read token and session stamp under lock, then release it before downloading. Bound image size, encrypted cache size and download time as in the [area specification](../design/taste-area-v1.md). Check the picture hash. On authorization refusal use `refresh_if_access_unchanged`, retry once, then fail the picture. A refused picture alone never signs anyone out; the existing response to an invalid or reused session remains unchanged. Recheck the session stamp before saving and clear cached pictures on leave and account deletion. A separate limited image client prevents downloads blocking session or chat work.

**Evidence.** Test disabled builds, old and disabled servers and deep links; bar, back and ordinary chat; accessibility and scaling; failed, oversize and slow pictures, refresh races, account changes and cache limits; and local clearing on leave.

## Not decided here

**Before release:** decide whether friends compare ships after its separate test and its timing relative to notifications and visual renewal. Memes stays switched off in every released build until its open decisions are resolved and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** The optional area is visible and image work does not hold the session lock.
- **Negative:** Build and server switches and account-change checks must stay aligned.

## Alternatives considered

- **A row in You:** hides the area from the main navigation.
- **Download under the session lock:** a slow image can block chat and sign-in.

## Revisit when

Evidence supports changing the entry point or the set of top-level places changes.

## Related rules

- `docs/governance/07_ui_structure.md` (`UIA-002`, `UIA-010`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-009`, `UID-011`, `UID-012`)
- ADR-030, ADR-064, ADR-067
