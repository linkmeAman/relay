# ADR-073: Three Looks the User Chooses

- **Status:** Accepted (owner, 2026-12-27); partially superseded by [ADR-074](ADR-074-in-app-updates.md) (the look as the only exception to UID-033, Decision 6)
- **Date:** 2026-12-27
- **Deciders:** project owner
- **Supersedes:** ADR-030, Decision 1 only

## Context

ADR-030 gives Relay one brand palette with a light and a dark version. The phone's setting decides which one is shown. The owner finds the dark version dull. They liked all three livelier colour studies and asked that every user can choose between them and change at any time. They want the light look as the default. They also asked for a redraw of every page.

UID-003 requires a light and a dark palette, UID-007 requires WCAG 2.2 AA contrast, UID-013 forbids a status told by colour alone, UID-037 requires a reason for every new package, and SEC-001 forbids sensitive data in logs. ADR-067 decides the navigation in both build variants.

## Decision

1. **Three looks.** *Sunset* (dark, plum with coral, pink and amber), *Pop* (dark, midnight blue with flat coral, blue, yellow, mint and lilac) and *Fresh* (light, cream with pastel blocks and dark ember). They replace the light and the dark palette of ADR-030 Decision 1. Shape, type, spacing, icons and the name stay as ADR-030 decides.
2. **One set of pages.** A look is only a set of colour values, with the blends that Decision 4 allows, given to the pages through theme roles. Layout, texts, components and behaviour are the same in all three. No page or component asks which look is active; it asks for a colour role. Only the previews on the Look page read the values of a look that is not active.
3. **Colour roles.** Every look gives an explicit value to each `ColorScheme` role and each `RelaySemanticColors` role. New semantic roles cover the three areas (Chats, Memes, You), a finished and a current step, icon tiles, card edges, the focus ring and drawn pictures. Every theme carries its own set; there is no fallback by brightness. The full table of values and the checked pairs is part of the pull request that adds them.
4. **Use of colour.**
   - Buttons are flat. Sunset may blend coral into pink only in a hero block and the chosen tab. Pop and Fresh have no blends.
   - Message bubbles use calm tones instead of the solid ember of ADR-030. Side, shape and status icon tell own and received messages apart, never colour alone.
   - Destructive actions always have a clear verb and an icon.
5. **Choice.** You > Settings > Look offers *Fresh*, *Sunset* and *Pop*, each with a preview and its name. *Fresh* is the default for everybody, whatever the light or dark setting of the phone is. A tap applies a look at once, and it stays until the user changes it.
6. **Storage.** The choice is one key in the existing key-value store on the phone, apart from the session. This is an exception to UID-033 and to the stored state of ADR-021, because the look is needed before the engine is open and when it can't open; UID-033 is updated to say so. The choice is read before `runApp`. It is never sent to the server and survives signing out. A missing, unknown or unreadable value means *Fresh*. If saving fails, the look still changes and the page says that it was not saved.
7. **Start of the app.** The system's own launch screen appears before Relay can read the choice. It is ember with the white mark for every look and both phone settings, and the first Flutter page continues it. Every other Flutter frame shows the chosen look, also the loading page and the start error page. Status and navigation bar icons follow the brightness of the active look.
8. **No new package** and no wallpaper colours. More looks, or colours the user mixes, need a new decision.
9. **Tests.** A test checks every listed foreground and background pair of all three looks: 4.5:1 for text and 3:1 for large text, controls and meaningful icons. Page goldens exist for Pop and Fresh, which replace dark and light. The goldens of the shared components and of a few representative pages exist for all three looks. Large text (200%) is tested for the Look page and every changed page.
10. **Order.** The roles and palettes come first, with Fresh for everybody. The Look page follows when every page takes its colours from roles. Then the shared components and the pages are redrawn in groups.

## Consequences

- **Positive:**
  - Users get a livelier app and a look they like, and everybody starts with the same one.
  - Pages stay simple, because they know roles and not looks.
  - Contrast is checked by a test for every look, instead of by eye.
- **Negative:**
  - Every golden changes once, and the shared ones exist three times.
  - Each new colour role needs three values and its contrast pairs.
  - Relay no longer follows the phone's dark mode by itself. Somebody who wants a dark app chooses Sunset or Pop once.
  - ADR-030's recognisable solid ember bubble goes away.

## Alternatives considered

- **One new palette with a light and a dark version:** less work, but the owner wants all three to be available.
- **Different layouts for each look:** more variety, but three times the design, tests and errors.
- **Follow the phone's light or dark setting:** familiar from other apps, as the only rule or as a fourth choice *Automatic*. The owner prefers one light default and three plain choices.
- **Save the choice in the account:** it would follow the user to a new phone, but it needs a server field and a protocol change for something people often want to differ between phones.
- **A preferences package:** the existing store already does what is needed.

## Revisit when

- Users ask for a look that follows the phone's dark mode, for more looks or for the same look on all their devices.
- A look fails accessibility tests, or almost nobody uses it.
- Desktop clients are planned.

## Related rules

- `docs/governance/08_ui_design_and_decisions.md` (`UID-001` to `UID-014`, `UID-033`, `UID-036`, `UID-037`)
- `docs/governance/07_ui_structure.md` (`UIA-002`, `UIA-010`, `UIA-030` to `UIA-035`)
- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-012`)
