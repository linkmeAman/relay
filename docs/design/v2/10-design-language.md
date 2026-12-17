# 10 — Design language "Baton"

> Relay passes your message like a baton in a relay race: fast, hand to hand, never dropped. Everything visual and verbal comes from that one idea: **warm energy, forward motion and dependable handoff.**

All values below are **tokens**. They live in `apps/mobile/lib/core/ui/tokens/` (UID-002), and nothing outside `core/ui/` may use a raw color, `TextStyle(` or a numeric `EdgeInsets` (UID-006).

## 1. Principles (use these to settle any design question)

1. **One hero per screen.** Every screen has one primary action, in ember, placed in the bottom thumb zone. Everything else is quieter: tonal, outlined or text.
2. **Say it big, ask one thing.** Auth screens ask one question per screen in a large headline. No walls of fields.
3. **Motion means progress.** Things move forward (left to right, bottom to top) when the user advances. They never bounce for decoration.
4. **Warm, never loud.** Ember is used sparingly: the primary button, the FAB, your own bubbles, unread badges and the brand mark. Surfaces are warm off-white, or warm near-black in dark mode.
5. **Status is never color alone.** Every state pairs an icon or text with its color (UID-013).
6. **Personality in the calm moments.** Welcome, empty, success and loading states can be playful. Errors, security and money-like moments stay plain and helpful.

## 2. Color tokens (`relay_colors.dart`, `relay_semantic_colors.dart`)

Build `ColorScheme(...)` **explicitly with every role** below, not with `fromSeed`. `surfaceTint` = `primary`, `shadow` and `scrim` = `#000000`. All pairs below were checked for WCAG 2.2 AA (text ≥ 4.5:1, UI ≥ 3:1). Extend `test/core/ui/tokens/contrast_test.dart` to assert **every** text pair listed here.

### 2.1 ColorScheme roles

| Role | Light | Dark | Use |
|---|---|---|---|
| primary | `#C2381A` ember | `#FF8A65` | Primary button, FAB, badges, brand mark, links-as-actions, focus ring |
| onPrimary | `#FFFFFF` (5.4:1) | `#3A0A00` (7.4:1) | Text and icons on primary |
| primaryContainer | `#FFDBCF` | `#7A2410` | Selected chips, hero roundel, highlight surfaces |
| onPrimaryContainer | `#5E2B1D` (8.9:1) | `#FFDBCF` (7.8:1) | |
| secondary | `#2B2E83` indigo | `#BEC2FF` | Inline links, "read" ticks (later), info accents |
| onSecondary | `#FFFFFF` | `#1A1D6E` | |
| secondaryContainer | `#E0E0FF` | `#2F3388` | Info banners |
| onSecondaryContainer | `#14165C` | `#E0E0FF` | |
| tertiary | `#7A5200` | `#FFB952` | Warning accents (same values as `warning`) |
| onTertiary | `#FFFFFF` | `#432C00` | |
| tertiaryContainer | `#FFDDB0` | `#5C3A00` | Warning banners |
| onTertiaryContainer | `#281800` | `#FFDDB0` | |
| error | `#B3261E` | `#F2B8B5` | Error text and icons |
| onError | `#FFFFFF` | `#601410` | |
| errorContainer | `#F9DEDC` | `#8C1D18` | Error banners, failed bubbles |
| onErrorContainer | `#410E0B` | `#F9DEDC` | |
| surface | `#FFF8F4` warm paper | `#17120F` warm ink | Scaffold background |
| onSurface | `#1A1410` (17.4:1) | `#F4EDE9` (16:1) | Primary text |
| onSurfaceVariant | `#5C534D` (7.1:1) | `#D3C4BC` (11:1) | Secondary text, previews, meta |
| surfaceContainerLowest | `#FFFFFF` | `#110D0B` | Text fields |
| surfaceContainerLow | `#FCF1EB` | `#1F1A17` | Cards, list sections |
| surfaceContainer | `#F7EBE4` | `#241E1B` | App bar on scroll, composer bar |
| surfaceContainerHigh | `#F1E5DE` | `#2F2825` | Incoming bubbles, sheets |
| surfaceContainerHighest | `#EBDFD8` | `#3A3330` | Date chips, avatar fallback |
| outline | `#857770` (4.1:1) | `#A08D85` (5.9:1) | Field borders, dividers that must be seen |
| outlineVariant | `#D8C9C1` | `#52443D` | Decorative dividers only |
| inverseSurface | `#362F2B` | `#F4EDE9` | Snackbars |
| onInverseSurface | `#FBEEE8` | `#362F2B` | |
| inversePrimary | `#FFB59F` | `#C2381A` | Snackbar action |

### 2.2 Relay semantic extension (`RelaySemanticColors extends ThemeExtension`)

| Token | Light | Dark | Use |
|---|---|---|---|
| success / onSuccessContainer pair | `#1B6E2C` text on surface · container `#C9F0CF` with on `#0B3D16` | `#8ADB9A` · container `#1E4D28` with on `#C9F0CF` | "Verified", success banners |
| warning (= tertiary) | `#7A5200` | `#FFB952` | Warning text and icons |
| bubbleOutgoing / onBubbleOutgoing | `#C2381A` / `#FFFFFF` (5.4:1) | `#7A2410` / `#FFE6DC` (8.4:1) | Your messages (solid ember: the brand's signature) |
| bubbleOutgoingMeta | `#FFFFFF` (time and ticks in your bubble; `#FFE3D9` **fails**, don't use it) | `#F5C2B2` (6.3:1) | |
| bubbleIncoming / onBubbleIncoming | `#F1E5DE` / `#1A1410` | `#2F2825` / `#F4EDE9` | Their messages |
| bubbleIncomingMeta | `#5C534D` | `#D3C4BC` | |
| bubbleFailed / onBubbleFailed | `#F9DEDC` / `#410E0B` | `#8C1D18` / `#F9DEDC` | A failed outgoing message replaces the ember bubble |
| unreadBadge / onUnreadBadge | primary / onPrimary | primary / onPrimary | |
| avatarPalette (6 bg/fg pairs) | `#FFDBCF/#5E2B1D`, `#E0E0FF/#14165C`, `#C8EDE6/#0B3B34`, `#FFE0B2/#4A2C00`, `#F3D9F0/#4B1546`, `#DDEBC8/#253A0A` | `#5E2B1D/#FFDBCF`, `#2F3388/#E0E0FF`, `#1E4D45/#C8EDE6`, `#5C3A00/#FFE0B2`, `#5E2759/#F3D9F0`, `#344A1A/#DDEBC8` | Avatars. Index = stable FNV-1a 32-bit hash of the lowercase handle, mod 6. This replaces today's `sum(codeUnits) % 4`. |
| brandSplash | `#C2381A` | `#17120F` | Splash and boot background (must match the native splash, `design/16`) |
| brandGlyphOnSplash | `#FFFFFF` | `#FF8A65` | |

Dynamic (wallpaper) color: **off**. `ThemeMode.system`, with no in-app toggle in v2.

## 3. Typography (`relay_typography.dart`)

Two families, bundled (ADR-030). **Sora** for display and headlines (personality), **Inter** for everything read at length (clarity). Use tabular figures (`FontFeature.tabularFigures()`) for every time, count and code.

| M3 style | Family / weight | Size / line height (sp) | Letter spacing | Used for |
|---|---|---|---|---|
| displaySmall | Sora 700 | 34 / 40 | -0.5 | Welcome headline |
| headlineLarge | Sora 700 | 30 / 36 | -0.25 | Auth step question ("Pick your username") |
| headlineMedium | Sora 600 | 26 / 32 | 0 | Empty-state titles, You-hub name |
| headlineSmall | Sora 600 | 22 / 28 | 0 | Sheet titles, dialogs |
| titleLarge | Sora 600 | 20 / 26 | 0 | App bar titles, wordmark fallback |
| titleMedium | Inter 600 | 16 / 22 | 0.1 | Chat row names, section headers |
| titleSmall | Inter 600 | 14 / 20 | 0.1 | Small headers |
| bodyLarge | Inter 400 | 16 / 24 | 0.15 | Message text, input text, step helper text |
| bodyMedium | Inter 400 | 14 / 20 | 0.25 | Previews, descriptions |
| bodySmall | Inter 400 | 12 / 16 | 0.4 | Footnotes |
| labelLarge | Inter 600 | 15 / 20 | 0.1 | Buttons |
| labelMedium | Inter 500 | 12 / 16 | 0.5 | Chat-row time, badges (tabular) |
| labelSmall | Inter 500 | 11 / 16 | 0.5 | Bubble time (tabular), date chips |
| code digits (custom `RelayTypography.code`) | Inter 600 | 28 / 34 | 0 | 6-digit code boxes (tabular) |

**Font files** (`apps/mobile/assets/fonts/`, static TTF only):
- `Sora-SemiBold.ttf`, `Sora-Bold.ttf`
- `Inter-Regular.ttf`, `Inter-Medium.ttf`, `Inter-SemiBold.ttf`
- `OFL-Sora.txt`, `OFL-Inter.txt`
- `SOURCES.md`, listing each file's download URL, version and SHA-256

Sources: the Inter release zip from `github.com/rsms/inter/releases` (static TTFs), and Sora from `github.com/google/fonts/tree/main/ofl/sora`. If only a variable font is available, make static instances with `fontTools.varLib.instancer` (`pip install fonttools` into a temporary venv) and record that in `SOURCES.md`. Register both licenses in `main.dart` with `LicenseRegistry.addLicense`.

## 4. Spacing, layout and sizing (`relay_spacing.dart`, `relay_layout.dart`)

- **Spacing scale (UID-004, fixed):** `xs 4 · sm 8 · md 12 · lg 16 · xl 24 · xxl 32`. Get larger gaps by stacking tokens (for example `xxl + lg`) through a `RelaySpacing.gap(…)` helper, never with a new number.
- **Screen gutters:** auth and You screens use `xl` (24). Lists use `lg` (16).
- **Max content width:** auth 440, lists and conversation 640. Center the content on wide screens and tablets.
- **Touch targets:** at least 48×48 dp everywhere (UID-008). Primary buttons are **56 dp** tall and full width on auth screens.
- **Bottom action zone:** primary buttons sit at the bottom with `lg` (16) above the bottom inset and lift above the keyboard (`MediaQuery.viewInsetsOf`). Never jam them against the screen edge.
- **Edge-to-edge:** Flutter 3.50 targets SDK 36, so the app draws behind the system bars. Every screen respects `SafeArea` or `MediaQuery.paddingOf`.

## 5. Shape (`relay_radius.dart`)

| Token | Value | Use |
|---|---|---|
| `baton` | 6 | The sender-side bottom corner of a bubble that ends a group |
| `joined` | 8 | Sender-side corners that face the next bubble of the same group |
| `sm` | 12 | Chips, date chips, small cards, snackbars |
| `md` | 16 | Text fields, code boxes, cards, banners |
| `bubble` | 20 | Bubble corners |
| `lg` | 24 | Bottom sheets (top corners), dialogs, hero roundel |
| `pill` | 999 | Buttons, FAB, badges, search field |

**The baton bubble.** Every corner is 20, except:
- the **last** bubble of a group: the corner on the sender's side at the bottom is 6 (outgoing: bottom-right; incoming: bottom-left);
- the middle and first bubbles of a group: 20 everywhere, except that the corners facing the next bubble on the sender side are 8 (`RelayRadius.joined = 8`).

The result reads as a stack of messages handed off from the sender's side. No tails.

## 6. Elevation, borders and depth

Depth is tonal (surface containers), not shadow. Shadows appear only on the FAB (level 3) and on the snackbar. Hairline dividers use `outlineVariant`, and only between sections, never between chat rows (use spacing). Text fields have an `outline` border at 1 dp; when focused it becomes `primary` at 2 dp.

## 7. Voice and tone (all copy goes in ARB, UID-014)

**We sound like** a quick, warm friend who's good with tech. Short sentences, active voice, contractions, second person.

| Moment | Tone | Example |
|---|---|---|
| Welcome and empty states | Warm, a little playful | "Pass it on." · "No chats yet. Your first one's a tap away." |
| Success | Brief celebration | "You're in." · "Verified. Welcome to Relay." |
| Progress and waiting | Calm, specific | "Connecting…" · "Sending…" |
| Errors | Plain: what happened, then what to do | "That code didn't match. Check the email and try again." |
| Security and destructive | Neutral, exact, no jokes | "Sign out of this device? You'll need your password to sign back in." |

**Rules**
- Use sentence case everywhere. No ALL CAPS and no exclamation marks in errors.
- Use at most one exclamation mark per screen, and only on success.
- The UI says **"username"**; the API calls it a handle. Always show it with `@`.
- The UI says **"chat"**, never "conversation".
- Name buttons by what they do ("Send code", "Create account"), never "Submit" or "OK", except "OK" for a pure acknowledgement.
- Never blame the user. Never show raw error codes or engine text (UID-041).
- Password reset and resend never reveal whether an account exists ("If an account uses that email, we've sent a code.").
- Count strings use ICU plurals (UID-016).

## 8. Iconography

- Use Material **rounded** icons (`Icons.*_rounded`) everywhere for a softer feel that matches the pills. Don't mix them with outlined or sharp icons.
- Default size 24, dense 20. Status ticks are 16 inside bubbles, with a 48 dp hit area where interactive.
- Every icon-only control has a localized tooltip or semantics label (UID-009).
- The brand mark is **not** a Material icon. It's the `RelayMark` painter (§10).

## 9. Motion (`relay_motion.dart`)

| Token | Value |
|---|---|
| `instant` | 0 ms |
| `short` | 150 ms |
| `medium` | 300 ms |
| `long` | 450 ms |
| `hero` | 900 ms (welcome mark draw-in, once) |
| `standard` | `Cubic(0.2, 0, 0, 1)` |
| `enter` (emphasized decelerate) | `Cubic(0.05, 0.7, 0.1, 1)` |
| `exit` (emphasized accelerate) | `Cubic(0.3, 0, 0.8, 0.15)` |

| Pattern | Spec |
|---|---|
| **Shared axis X** (auth steps, Welcome → Sign up/in) | Incoming page: slide from +30 dp to 0 and fade 0→1 over `medium` with `enter`. Outgoing: slide 0 to -30 dp and fade 1→0 over `short` with `exit`. Reversed on back. Implement it as a `PageTransitionsBuilder` / `CustomTransitionPage` in `core/ui/motion/`. |
| **Fade through** (Boot → Welcome/Chats, sign-in → Chats) | Outgoing fades out over the first 35% of `medium`. Incoming fades in and scales 0.92→1 over the remaining 65%. |
| **Drill-down** (Chats → Conversation, You → Devices) | Platform default: Android predictive back (`PredictiveBackPageTransitionsBuilder`) and iOS `CupertinoPageTransitionsBuilder`. Keep the edge swipe working. |
| **Send handoff** | A new outgoing bubble rises 8 dp and fades in over `short` with `enter`. |
| **Tick change** | Cross-fade between status icons over `short`. |
| **Code error shake** | 3 horizontal oscillations of ±8 dp over `medium`, plus an error haptic. |
| **Welcome mark** | The baton arc draws in (path trim 0→1) and the dot lands over `hero`. Plays once per cold start, never loops. |
| **FAB** | Extended to icon-only on scroll down, back on scroll up, over `short`. |

**Reduced motion (UID-012).**
- `RelayMotion.reduced(context)` is true when `MediaQuery.disableAnimationsOf(context)` or `MediaQuery.accessibleNavigationOf(context)` is true, or `View.of(context).platformDispatcher.accessibilityFeatures.reduceMotion` is true.
- When reduced:
  - Transitions become a fade of `short` or less, or are instant.
  - The shake becomes an instant field highlight.
  - The welcome mark is drawn complete.
  - The send handoff is instant.
- Every animated widget must read this, and tests cover both modes.

## 10. Brand mark and illustrations (`core/ui/brand/`, `CustomPainter`, theme-colored)

- **`RelayMark`** is the app-icon glyph: a lowercase "r" whose shoulder throws a dot forward, the baton (exact geometry in `design/16` §1). It paints in a given color at any size. It is used on Welcome (96 dp), Boot (`size: 288`, the viewport size, matching the native splash; `design/16` §5) and About (48 dp).
- **`RelayWordmark`**: "relay" in Sora 700 at the given size, with `RelayMark` optionally to its left.
- **Illustrations** (each is a `CustomPainter` with semantics excluded, since it is decorative; the text next to it carries the meaning), at 160 dp square:

  | Illustration | Picture | Used on |
  |---|---|---|
  | `RelayIllustration.handoff` | Two rounded "hands" (pill shapes) and the dot passing between them along an arc | Welcome |
  | `RelayIllustration.emptyChats` | Two speech-bubble outlines, one ember-filled, with the dot between them | Chats empty state |
  | `RelayIllustration.inbox` | An envelope outline with the dot rising out of it | Code screen, forgot password |
  | `RelayIllustration.noResult` | A magnifier ring with a small "?" | New chat, not found |
  | `RelayIllustration.offline` | A broken arc with the dot resting | Offline or error states |
  | `RelayIllustration.success` | The dot landing in a ring, with three short spark lines | Verified, password reset |

  - Colors: `primary`, `primaryContainer` and `onSurfaceVariant` only.
  - Strokes are 6 dp at 160 dp size, with round caps.
  - Keep them simple: about 3–6 shapes each. They must read at 96 dp.

## 11. Haptics (`core/ui/feedback/relay_haptics.dart`, a wrapper over `HapticFeedback`)

| Event | Haptic |
|---|---|
| Message sent | `lightImpact` |
| Code verified, account created, password reset | `mediumImpact` |
| Wrong code, failed action | `heavyImpact` |
| Long-press on a message or row | `selectionClick` |

Never use haptics as the only signal. Under reduced motion, haptics stay on, since they are not motion.

## 12. Accessibility baseline (all binding; P8 verifies)

- Contrast meets §2. Targets are at least 48 dp. Screens work at a 200% text scale with no overflow: bubbles and rows grow, time wraps under the text, and app bar titles ellipsize.
- Semantics:
  - **Bubble:** merged into one node: "You, 14:02, Sent. <text>" or "@asha, 14:03. <text>". A failed bubble is a button: "Not sent. Double-tap for options."
  - **Chat row:** "@asha, 2 unread, Yesterday, <preview>".
  - **Code field:** one field labelled "6-digit code".
  - **Connection banner:** a polite live region.
- Focus order follows the visual order (UID-010). Auth fields autofocus. `TextInputAction.next` / `.done` are wired.
- Autofill: `AutofillGroup` with `AutofillHints.username`, `.email`, `.newPassword` / `.password` and `.oneTimeCode`.
