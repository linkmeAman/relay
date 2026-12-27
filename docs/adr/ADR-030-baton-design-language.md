# ADR-030: "Baton" Design Language, Bundled Fonts, Single-Stack Navigation and Icon Pipeline

- **Status:** Accepted (owner, 2026-12-09); Decision 1 superseded by ADR-073; Decision 5 superseded by ADR-067 only while the Memes build switch is on
- **Date:** 2026-12-09
- **Deciders:** project owner

## Context

The G2 app (UI1) uses a seed-generated Material 3 scheme (`RelayColors.seed = 0xFF3A5BDB`), the platform default font, the stock Flutter launcher icon, a two-tab bottom bar (Chats, Settings) and multi-field auth forms. The owner judged it generic and hard to navigate. They asked for a distinctive design language at consumer-app level (Instagram/Zomato class), an obvious navigation model and a custom app icon. UID-001…044 and UIA-001…043 stay binding: Material 3 base, tokens in `core/ui/tokens/`, `Relay*` components, the 4/8/12/16/24/32 spacing scale, WCAG AA, 200% text, reduced motion and goldens. UID-037 requires a justification for every new pub package. UIA-002 lists the feature folders `auth, conversations, chat, devices, profile, settings`.

## Decision

1. **Brand "Baton".** Ember `#C2381A` primary (dark theme: `#FF8A65`), indigo `#2B2E83` accent, warm neutrals. Every role gets an explicit hex for light and dark, defined in `design/10-design-language.md` and implemented as tokens in `core/ui/tokens/`. `ColorScheme` is built by hand: `ColorScheme(...)` with every role set, **not** `fromSeed`. Dynamic (wallpaper) color is off.
2. **Typography.** Sora (SemiBold 600, Bold 700) for display and headline styles, Inter (Regular 400, Medium 500, SemiBold 600) for everything else. Both are SIL OFL 1.1, **bundled as static TTF assets** under `apps/mobile/assets/fonts/` and declared in `pubspec.yaml` `fonts:`. The OFL license is registered with `LicenseRegistry`. No `google_fonts` package and no runtime font fetching.
3. **No new pub packages for v2 UI.** Shared-axis and fade-through transitions, the 6-box code field, illustrations (`CustomPainter`), haptics (`HapticFeedback`), clipboard and the "open mail app" method channel are built with the Flutter SDK inside `core/ui/` or `services/`.
4. **Shape.** Pill buttons (fully rounded), 16 dp fields, 24 dp sheets, and message bubbles with 20 dp corners where the sender-side bottom corner is 6 dp (the "baton corner"). Radii live in `RelayRadius`.
5. **Navigation: single stack, chats are home.** No bottom `NavigationBar`. The chats screen's app bar has the wordmark plus connection status and an avatar button that opens the "You" hub (profile, devices, settings, sign out). An extended FAB "New chat" starts a chat. Auth is a separate stack. Signing in replaces the stack (`go`), never `push`.
6. **Feature folders (amends UIA-002).** `auth`, `chat` (chats list, new chat, conversation; they share one `ChatRepository` and its reconnect bus), `devices`, `profile` and `settings`. `conversations` is folded into `chat`, because splitting it would duplicate the engine subscription logic or force a cross-feature import (UIA-010). After acceptance, update the UIA-002 rule text to match.
7. **Icon pipeline.**
   - An SVG master in `apps/mobile/branding/` and a checked-in script `scripts/gen-app-icons.sh` using `rsvg-convert` produce the legacy Android mipmaps and the iOS 1024 px icons.
   - The Android adaptive icon (foreground, background and monochrome) and the splash are hand-written VectorDrawable/XML.
   - No `flutter_launcher_icons` and no `flutter_native_splash`.

## Consequences

- **Positive:**
  - Recognisable brand. Zero new pub dependencies, so no supply-chain or binary-size risk under UID-037.
  - Fonts work offline and golden tests are deterministic.
  - Navigation is learnable from the first screen.
  - The icon is reproducible from source.
- **Negative:**
  - About 1 MB of font assets.
  - Hand-built motion and code-entry widgets must be maintained in `core/ui`.
  - Every component golden changes and must be regenerated on Linux.
  - A third top-level destination (calls, stories) would need a later ADR to add a bottom bar.

## Alternatives considered

- **Seeded M3 scheme with `DynamicSchemeVariant.fidelity`:** faster, but it still drifts toward pastel tones and gives no exact brand control.
- **`google_fonts`, `animations`, `pinput` and `flutter_launcher_icons`:** less code, but four new dependencies, each needing a UID-037 justification. Runtime font fetching breaks offline use and goldens.
- **Keep the two-tab bottom bar:** Material 3 guidance is 3–5 destinations, and the owner reported the current navigation as confusing.
- **Split `conversations` from `chat`:** matches UIA-002 literally, but needs a shared engine-subscription service moved under `services/` behind a port. That is more refactor risk for no user value now.

## Revisit when

- A third top-level destination is planned.
- Brand research or user testing shows the ember palette or the fonts fail accessibility or recognition.
- The Flutter SDK ships M3 Expressive shapes or motion natively.

## Related rules

- `docs/governance/08_ui_design_and_decisions.md` (`UID-001`–`UID-014`, `UID-036`, `UID-037`, `UID-040`)
- `docs/governance/07_ui_structure.md` (`UIA-002`, `UIA-010`, `UIA-030`–`UIA-035`, `UIA-040`)
- `docs/governance/01_decision_governance.md` (`DEC-001`)
