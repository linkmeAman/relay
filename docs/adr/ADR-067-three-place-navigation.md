# ADR-067: Three-Place Navigation with a Floating Bar

- **Status:** Accepted (by the project owner, 2026-12-26)
- **Date:** 2026-12-26
- **Deciders:** project owner
- **Supersedes:** ADR-030, Decision 5 only, while the Memes build switch is on

## Context

ADR-030 makes Chats home in a single stack without a bottom bar. Memes needs a directly available place alongside Chats and You. The rest of the app's look is unchanged by this decision.

## Decision

**Navigation.** When the Memes build switch is on, signed-in users have a floating rounded Material 3 bar with Chats, Memes and You, each with an independent navigation stack. Chats remains home. The bar appears on each place's first screen and is hidden on deeper screens. Reselecting a place returns it to its first screen. Android Back from a non-Chats root returns to Chats. Show the unread number on Chats.

**Space and access.** With large text or in a small window, the bar stands at the bottom edge at full width; the [area specification](../design/taste-area-v1.md) sets the thresholds. Follow the existing accessibility, text scaling and reduced-motion rules. Deep links and back behavior must work in both switch states.

**Scope.** This replaces only Decision 5 of ADR-030 and only while the build switch is on. When it is off, ADR-030 remains in force. The look of the rest of the app is not changed. With the build switch on, the three-place bar remains available on the first screens when the server switch is off, status fails or an older server returns 404. Memes shows a short not-available page; all other Memes pages and deep links lead there, and no Memes data is loaded. With the build switch off, there is no bar or Memes route, and ADR-030 applies.

**Evidence.** Test navigation, reselect, Android Back, unread count, deep links and hidden deeper screens, including both switch states and the text and window thresholds. Check accessible labels and focus order.

## Not decided here

**Before release:** decide the open rollout and area questions in ADR-064 through ADR-066. Memes stays switched off in every released build until these are decided and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** Memes is directly visible and each place retains its navigation state.
- **Negative:** Routing, deep links, back behavior and accessibility require verification in both switch states.

## Alternatives considered

- **Keep one stack with Memes in You:** makes the area harder to find.
- **Always show the bar:** takes space from conversations and focused flows.

## Revisit when

The set of top-level destinations changes or user testing shows navigation needs to change.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-012`)
- `docs/governance/07_ui_structure.md` (`UIA-030`, `UIA-031`, `UIA-032`, `UIA-033`, `UIA-034`, `UIA-035`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-009`, `UID-010`, `UID-011`, `UID-012`)
- ADR-030, ADR-066
