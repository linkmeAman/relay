# 11 — Components (`apps/mobile/lib/core/ui/components/`, `Relay*`)

Rules:
- Every component here lives in `core/ui/components/`. Exceptions: brand painters go in `core/ui/brand/`, motion in `core/ui/motion/`, haptics in `core/ui/feedback/`.
- Every component has a light and a dark **golden** plus a 200% text-scale golden where it holds text (UIA-040, UID-040).
- Every component has widget tests for its 48 dp targets, semantics, states and reduced motion.
- Feature code uses these components, never raw `FilledButton`, `TextField`, `AlertDialog` and the like. The only exceptions are layout primitives: `Column`, `Row`, `Padding` with token insets, `SizedBox` with token sizes, `ListView`, `CustomScrollView`, `Semantics`, `Expanded`/`Flexible`, `Align`/`Center`, `SafeArea`.
- Widget-only ephemeral state stays in a `StatefulWidget` (UID-034).

Legend: **Upd** = existing component restyled or extended (keep its public API source-compatible unless this spec says otherwise). **New** = add it.

## 1. Actions

### RelayButton (Upd)
- **API:** `RelayButton({required String label, VoidCallback? onPressed, bool loading = false, RelayButtonVariant variant = primary, RelayButtonSize size = regular, IconData? icon, bool expand = false})`
- **Variants:**
  - `primary`: filled, `primary` / `onPrimary`.
  - `tonal`: `primaryContainer` / `onPrimaryContainer`.
  - `outlined`: 1 dp `outline` border, `onSurface` text.
  - `text`: no container, `primary` text.
  - `destructive`: filled `error` / `onError`.
  - Keep `secondary` as a deprecated alias of `outlined` so the old call sites compile.
- **Sizes:** `regular` is 48 dp tall with labelLarge text. `large` is 56 dp tall with labelLarge at 16 sp, used for the auth hero CTA. Both are pill shaped (`RelayRadius.pill`) with horizontal padding of `xl`.
- **`expand: true`** makes the button full width.
- **Loading:**
  - Shows an 18 dp spinner in place of the icon or label. The width is frozen to the pre-loading width, so it doesn't jump.
  - `onPressed` is ignored while loading.
  - Semantics keep the label and add "busy" (`Semantics(liveRegion)`).
- **Disabled:** M3 default disabled colors. A disabled primary must still be visibly a button, at 38% on-surface (M3).
- **Press feedback:** ink ripple only. No scale animation.
- **Goldens:** `button_primary`, `button_variants` (all 5), `button_large`, `button_loading`, `button_icon`, `button_disabled`.

### RelayFab (New)
- **API:** `RelayFab({required String label, required IconData icon, required VoidCallback onPressed, bool extended = true})`
- An M3 extended FAB in `primary`/`onPrimary`, pill shaped, elevation 3, 56 dp tall.
- When `extended` changes, the label animates out over `RelayMotion.short`. The tooltip is always set to `label`.
- **Goldens:** `fab_extended`, `fab_collapsed`.

### RelayIconButton (New)
- **API:** `RelayIconButton({required IconData icon, required String tooltip, required VoidCallback? onPressed, RelayIconButtonStyle style = standard})`
- **Styles:**
  - `standard` (onSurfaceVariant).
  - `filled` (primary/onPrimary, used by composer Send).
  - `tonal`.
- Always 48×48 dp. The tooltip is also the semantics label (UID-009).

### RelayAvatarButton (New)
- **API:** `RelayAvatarButton({required String? handle, required String tooltip, required VoidCallback onPressed})`
- A 40 dp `RelayAvatar` inside a 48 dp target. If `handle` is null (still loading), it shows a neutral person glyph.

## 2. Inputs

### RelayTextField (Upd)
- **Added params:** `String? hint`, `int minLines = 1`, `int? maxLines = 1`, `Widget? suffix` (for example a paste button), `bool autofocus = false`, `TextCapitalization textCapitalization = none`, `int? maxLength` (no visible counter unless `showCounter`), `bool showCounter = false`, `bool readOnly = false` (takes no typing for now, without looking disabled).
- **Look:**
  - Filled with `surfaceContainerLowest`, 1 dp `outline` border at radius `md` (16), 56 dp minimum height.
  - The label floats.
  - Focused: 2 dp `primary` border.
  - Error: 2 dp `error` border, plus an error row under the field with a 16 dp `error_rounded` icon and the text (never color alone).
- The password toggle stays (eye icon shows the action). Its tooltips are "Show password" / "Hide password".
- **Goldens:** `text_field`, `text_field_focused`, `text_field_error`, `text_field_password`, `text_field_multiline`.

### RelayCodeField (New)
- **API:** `RelayCodeField({required TextEditingController controller, required ValueChanged<String> onCompleted, int length = 6, String? error, bool enabled = true, bool autofocus = true, required String semanticsLabel})`
- **Build:**
  - **One** real `TextField`, kept invisible but focusable. It has `keyboardType: number`, `autofillHints: [oneTimeCode]`, a digits-only formatter and a length limit.
  - Six visible boxes are painted from the controller text.
  - Do **not** build 6 separate fields.
- **Boxes:**
  - Up to 48 dp wide (`maxWidth: 48 dp`), 56 dp tall, radius `md`, `sm` (8 dp) gap. Below 328 dp available width, the gap shrinks to `xs` (4 dp); below 308 dp (such as 272 dp content width on a 320 dp screen with two 24 dp gutters), the painted boxes flex down proportionally to fit within the available width while the single unified field keeps a ≥ 48 dp accessible touch target (56 dp tall across the full row; `UID-008`). At 200% text the digits scale down to fit, and all six boxes stay visible.
  - Filled boxes have an `outline` border. The active (next) box has a 2 dp `primary` border and a blinking caret; the caret is static under reduced motion.
  - Error: every box gets an `error` border, the error row shows below, and the shake animation plays (§design 10/9).
- **Behaviour:**
  - Pasting or autofilling any string pulls out its first 6 digits.
  - Backspace on an empty position deletes the previous digit.
  - When the 6th digit arrives, call `onCompleted` once.
  - The field is disabled via `enabled` while the parent is busy (or resending in sign-up).
- **Semantics:** one node. The label is `semanticsLabel` ("6-digit code") and the value is "3 of 6 digits entered". The digits are not read aloud individually.
- **Goldens:** `code_empty`, `code_partial`, `code_full`, `code_error`.

### RelaySearchField (New)
- **API:** `RelaySearchField({required TextEditingController controller, required String hint, String? prefixText, ValueChanged<String>? onChanged, ValueChanged<String>? onSubmitted, bool autofocus = true})`
- Pill shaped, 48 dp, `surfaceContainerHigh` fill, a leading `search_rounded` icon, an optional `@` prefix, and a clear button (tooltip "Clear") when the field isn't empty.
- **Goldens:** `search_empty`, `search_filled`.

## 3. Feedback and status

### RelayBanner (Upd)
- **API:** `RelayBanner({required String message, required RelayBannerKind kind, String? actionLabel, VoidCallback? onAction, bool actionEnabled = true})`
- Kinds:
  - `info`: secondaryContainer + `info_rounded`.
  - `success`: success container + `check_circle_rounded`.
  - `warning`: tertiaryContainer + `warning_rounded`.
  - `error`: errorContainer + `error_rounded`.
- Radius `md`, padding `md`/`lg`, a live region. The optional action is a `RelayButton.text` on the right, or below the text at 200% scale. With `actionEnabled: false` it keeps its place but is disabled, for example while the action runs.
- **Goldens:** `banners` (all 4), `banner_action`, `banner_action_disabled`.

### RelayConnectionBanner (Upd)
- **v2 API** (legacy arguments omitted): `RelayConnectionBanner({RelayConnectionPhase? phase, Duration? notLiveFor, String? connectingLabel, String? updatingLabel, String? offlineLabel, String? serverUpdateLabel, String? replacedLabel, String? connectionFailedLabel, String? actionHint, VoidCallback? onAction, Duration threshold = const Duration(seconds: 2)})`, with `enum RelayConnectionPhase { live, connecting, updating, offline, serverUpdateNeeded, replaced, connectionFailed }`. v2 callers supply `phase`, `notLiveFor` and `connectingLabel`.
- Hidden when `live` or when `notLiveFor < threshold` (UID-018).
- A slim full-width strip under the app bar: 32 dp minimum height, `secondaryContainer`, a 16 dp icon: `sync_rounded` for connecting/updating, `cloud_off_rounded` for offline, `dns_rounded` for serverUpdateNeeded, `sync_disabled_rounded` for replaced and `sync_problem_rounded` for connectionFailed, and the label (labelMedium).
- It slides down over `short`, or appears instantly under reduced motion. It is a polite live region.
- **Stopped connection:** `connectionFailed` uses `sync_problem_rounded` and localized `connectionFailedLabel` "Can't connect – Retry" (ADR-042, UID-023). After the same 2 s threshold, supplying `onAction` makes the whole strip a button with a 48 dp minimum target, button semantics and `actionHint` "Retry". It calls `chatReconnect`, retaining credentials and pending sends; automatic recovery stays stopped until manual retry or a real lifecycle resume resets the failure count. No sign-out, redirect or modal. The same action API supports `replaced`; other phases ignore `onAction`.
- **Goldens required:** `connection_connecting`, `connection_offline`, `connection_failed` (light, dark and 200% text); also cover `connectionFailed` label, threshold and retry semantics/tap in widget tests. The `connection_failed` golden is outstanding: it is not generated yet.

### RelayStatusIcon (New, extracted from the bubble)
- **API:** `RelayStatusIcon({required RelayMessageStatus status, required String semanticsLabel, required Color color, double size = 16})`
- Icons (UID-019):
  - pending: `schedule_rounded`
  - sent: `check_rounded`
  - delivered: `done_all_rounded`
  - read: `done_all_rounded` inside a filled 16 dp circle (shape difference, not only color)
  - failed: `error_rounded`
- Status changes cross-fade over `short`.
- **Goldens:** `status_icons` (all 5, on both bubble colors).

### RelayBadge (New)
- **API:** `RelayBadge({required int count, required String semanticsLabel})`
- A pill: `BoxConstraints(minHeight: 20, minWidth: 20)` (size tokens `RelaySize.badge = 20`), horizontal padding `sm`, no vertical padding (the min height centers the text), labelMedium tabular text, `unreadBadge` colors.
- Shows `99+` above 99. Hidden when `count == 0`.
- **Goldens:** `badge` (1, 12, 99+).

### RelayLoadingView (Upd)
- **API:** `RelayLoadingView({required String label, bool compact = false})`
- A centered `RelayMark` pulse: opacity 0.4↔1 over 900 ms, static under reduced motion. Then a `CircularProgressIndicator` (primary, 24 dp) and the label in bodyMedium. `compact` shows only the 20 dp spinner and label in a row, for inline use.
- A live region.
- **Goldens:** `loading_view`, `loading_compact`.

### RelayEmptyView (Upd)
- **API:** `RelayEmptyView({required RelayIllustrationKind illustration, required String title, String? message, Widget? action})`. Also keep the old `IconData icon` constructor as `RelayEmptyView.icon(...)` for compatibility.
- The illustration is 160 dp, or 96 dp when height < 560 dp or text scale > 1.5. Title in headlineMedium, centered. Message in bodyLarge `onSurfaceVariant`, at most 2–3 lines. The action is underneath with `xl` spacing.
- **Goldens:** `empty_view`, `empty_view_action`.

### RelayErrorView (Upd)
- **API:** `RelayErrorView({required String message, String? title, VoidCallback? onRetry, String? retryLabel})`
- Uses the `offline` illustration. The retry button (`RelayButton.tonal`) shows only when `onRetry` is set (UID-017).
- **Goldens:** `error_view`, `error_view_permanent`.

### RelaySnackbar (New, a helper not a widget)
- **API:** `RelaySnackbar.show(BuildContext context, {required String message, String? actionLabel, VoidCallback? onAction})`
- A floating `SnackBar` with radius `sm`, inverse colors, and the action in `inversePrimary`. It lasts 4 s, or 8 s when it has an action.

## 4. Structure

### RelayScaffold (Upd)
- **API:** `RelayScaffold({String? title, required Widget child, List<Widget>? actions, Widget? floatingActionButton, Widget? bottomBar, bool scroll = true, bool showAppBar = true, RelayContentWidth width = form, Widget? leading, Widget? topBanner})`
- `bottomBar` is a pinned bottom area for auth CTAs. It lifts above the keyboard with `lg` padding.
- When the keyboard is closed and half the page cannot fit a touch target with the bar padding, a scrolling page places the bar after the form in the same scroll area.
- `topBanner` sits under the app bar (used for the connection banner).
- `width` is `form` (440) or `list` (640).
- The child is centered with the gutter for its width.

### RelayAppBar (New)
- **API:** `RelayAppBar({Widget? title, String? subtitle, Widget? leading, List<Widget>? actions, bool large = false})`
- `surface` background. On scroll it turns `surfaceContainer` with no shadow (scrolledUnderElevation 0, color change only).
- The title is titleLarge in Sora. The subtitle (labelMedium, `onSurfaceVariant`) is used for "@handle" or the connection phase.
- The leading back button uses `arrow_back_rounded` with the tooltip "Back".
- **Goldens:** `app_bar`, `app_bar_subtitle`.

### RelayStepHeader (New, replaces RelayHeader on auth screens; keep RelayHeader compiling until P8, then remove it if unused)
- **API:** `RelayStepHeader({required String title, String? body, int? step, int? stepCount, String? stepLabel})`
- An optional `RelayStepProgress` (below), then the title in headlineLarge (`xl` top spacing), then the body in bodyLarge `onSurfaceVariant` (`sm` spacing).
- **Goldens:** `step_header`, `step_header_progress`.

### RelayStepProgress (New)
- **API:** `RelayStepProgress({required int step, required int count, required String semanticsLabel})`
- `count` segments, each 4 dp tall with `xs` gaps and pill ends. Completed segments are `stepDone.fill`, the current one `stepNow.fill`, the rest `outlineVariant`.
- The segment width animates over `medium` (instant under reduced motion).
- Semantics: "Step 2 of 3".

### RelaySection (New)
- **API:** `RelaySection({String? title, required List<Widget> children})`
- An optional titleSmall header in `onSurfaceVariant` with `lg` padding, then a `surfaceContainerLow` card (radius `lg`, `cardBorder` edge) containing the children. The children are separated by `outlineVariant` dividers inset by `lg`.

### RelayCardSlice (New)
- **API:** `RelayCardSlice({required int index, required int length, required Widget child})`
- One row's part of a card with the look of `RelaySection`, for lists built row by row: chats, blocked people, and the found person on New chat (a card of one). `surfaceContainerLow`; every slice draws the `cardBorder` side edges, the first and the last also the top and bottom edge with `lg` corners. All but the first start with an `outlineVariant` divider inset by `lg`.
- **Goldens:** `card_slices` (one, two and three rows).

### RelaySettingsRow (New; replaces RelayListTile for non-chat rows)
- **API:** `RelaySettingsRow({required String title, String? subtitle, IconData? icon, Widget? trailing, VoidCallback? onTap, bool destructive = false, bool chevron = false})`
- At least 56 dp tall (72 with a subtitle). The leading icon stands on the `iconTile` pair; a destructive row keeps the tile and has icon and title in `error`, with a clear verb (ADR-073). Title in bodyLarge, subtitle in bodyMedium `onSurfaceVariant`. Trailing is a widget (a value text, colour dots) or `chevron_right_rounded`.

### RelaySheet (New)
- **API:** `RelaySheet.show<T>(BuildContext context, {required String title, required Widget child, bool scrollControlled = true, bool draggable = true})`
- A modal bottom sheet in `surfaceContainerHigh` with `lg` top radius, a drag handle (32×4 dp, `outline`), the title in headlineSmall, and `xl` padding. It respects the keyboard (padding by `viewInsets`). A close button is optional. A sheet that must stay open while it works is not `draggable`: it has no handle, and Back and a tap beside it can be held with `PopScope`.

### RelayDialog (New)
- **API:** `RelayDialog.confirm(BuildContext context, {required String title, required String body, required String confirmLabel, required String cancelLabel, bool destructive = false}) → Future<bool>`
- Radius `lg`, title in headlineSmall. The actions are right-aligned `RelayButton.text`. A destructive confirm uses `error` text color plus an icon-free label that says the action ("Sign out", "Remove device").

## 5. Chat building blocks

### RelayAvatar (Upd)
- **API:** `RelayAvatar({required String handle, double size = 48})`. The allowed sizes are tokens: `RelayAvatarSize.sm 32, md 40, lg 48, xl 56, hero 96`.
- A circle colored from the `avatarPalette` by FNV-1a(handle) % 6. The initials are 1–2 characters (the existing `initialsOf`) in Sora 600 at 40% of the size.
- Semantics: "@handle" (key `a11yAvatarOf`).
- **Goldens:** `avatar` (all sizes, 6 palette entries).

### RelayChatRow (New; replaces RelayListTile for chats)
- **API:**
  ```
  RelayChatRow({required String handle, required String title, String? preview,
    RelayPreviewKind previewKind = none, RelayMessageStatus? previewStatus, String? time,
    int unreadCount = 0, required String semanticsLabel, VoidCallback? onTap, VoidCallback? onLongPress})
  ```
  with `enum RelayPreviewKind { none, self, peer, parked, failed, draft }`.
- **Layout:**
  - 76 dp minimum height, `lg` horizontal padding.
  - A 56 dp avatar on the left.
  - Middle column:
    - Line 1: the title in titleMedium (`@asha`).
    - Line 2: the preview in bodyMedium `onSurfaceVariant`, 1 line, ellipsized.
      - `self` preview: prefix "You: " and show a 16 dp status icon before the text when the status is pending, sent or failed.
      - `parked`: italic "Message deleted".
      - `failed`: an `error_rounded` icon plus "Not sent" in `error`.
      - `draft`: "Draft:" in `secondary` at weight 600, then the unsent text. Two texts, each with its own reading direction. Only the unsent text is cut, also at 200 % text; the word is cut only if it has no room even alone. No status icon.
  - Right column, top-aligned: the time (labelMedium tabular).
  - Below the time: a `RelayBadge` when `unreadCount > 0`.
  - **Large text:** from 130 % text, or when the time would take half of the room beside the avatar, time and badge stand on one line below the preview (time at the start, badge at the end). The title and the app's own words in the preview ("Message deleted", "No messages yet", "Tap to start chatting") then wrap instead of being cut; a message or draft stays on one line.
  - **Right-to-left:** the row mirrors, the name does not: the `@` stays in front and a cut is at the end of the name. The screens pass the name through `shownName`.
- **Unread:** the title and preview switch to `onSurface` at weight 600, and the time turns `primary`. Paired with the badge, so it is not color alone.
- **Semantics:** one merged node with `semanticsLabel` (built by the screen from ARB plurals), plus button semantics.
- **Goldens:** `chat_row` (read), `chat_row_unread`, `chat_row_self_pending`, `chat_row_failed`, `chat_row_draft`, `chat_row_parked`, `chat_row_long_unread`.

### RelayMessageBubble (Upd)
- **Added params:** `RelayBubblePosition position = single` (`single | first | middle | last`), `VoidCallback? onLongPress`. Removed: the internal "Tap to retry" row moves into a status line (see below). `retryLabel` stays as the text of that line.
- **Layout:**
  - Max width is 78% of the available width, or the `maxBubbleWidth` token of 480 on wide screens.
  - Padding is `md` horizontal and `sm` vertical.
  - Body in bodyLarge. Time and status sit at the bottom right inside the bubble (labelSmall tabular + `RelayStatusIcon` 16 dp), in the bubble's meta color. At 200% text they wrap onto their own line.
- **Colors:**
  - Outgoing uses the calm `bubbleOutgoing` tone of the chosen look (ADR-073).
  - Incoming uses `bubbleIncoming`.
  - Failed outgoing uses `bubbleFailed` with a 1 dp `error` border and a status line under the text: `error_rounded` + "Not sent · Tap for options".
- **Shape:** the baton corners from `design/10` §5, chosen by `position` and direction. The small corner is on the sender's side in both reading directions.
- **Parked:** italic "Message deleted" with `block_rounded`, `onSurfaceVariant`, no status icon.
- **Spacing:** `xs` (4) between bubbles in a group and `md` (12) between groups. Only the UID-004 scale is allowed; there are no 2 dp gaps.
- **Semantics:** see `design/10` §12. Exclude the inner icons from semantics.
- **Goldens:**
  - `bubbles`: incoming single, outgoing sent, outgoing pending, outgoing failed, parked.
  - `bubble_group`: first, middle and last for both directions.
  - `bubble_long_failed`: a long failed message with a link and an emoji.
  - All at 200% text.

### RelayDateChip (New; replaces RelayDateSeparator, which becomes a deprecated alias)
- **API:** `RelayDateChip({required String label})`
- A centered pill with `surfaceContainerHighest` fill and labelSmall text in `onSurfaceVariant`, padding `xs`/`md`, and `md` vertical margin. No lines.

### RelayUnreadDivider (New)
- **API:** `RelayUnreadDivider({required String label})` ("New messages")
- A 1 dp `outlineVariant` line across the column with the label in the middle: labelSmall in `onSurfaceVariant` on `surface`, without a chip. Shown above the first unread message when a chat opens.

## 6. Brand (`core/ui/brand/`)

- **`RelayMark({required double size, Color? color, bool animate = false})`.** `CustomPainter` geometry is in `design/16` §1. With `animate: true` it plays the hero draw-in once (§design 10/9).
- **`RelayWordmark({required double height, bool withMark = true})`.**
- **`RelayIllustration({required RelayIllustrationKind kind, double size = 160})`.** Kinds: `handoff, emptyChats, inbox, noResult, offline, success`.
- **Goldens:** `brand_mark` (sizes 24/48/96, light and dark), `wordmark`, and `illustrations` (all 6 in one grid, light and dark).

## 7. Motion (`core/ui/motion/`)

- `RelayMotion`: duration and easing tokens, plus `static bool reduced(BuildContext)` and `static Duration of(BuildContext, Duration)`. The latter returns zero (or `short` for fades) when reduced.
- `RelaySharedAxisPage<T>` (a `CustomTransitionPage`) and `RelayFadeThroughPage<T>`, used by the router.
- `RelayShake`, a widget wrapper with an imperative `shake()` through a `GlobalKey<RelayShakeState>` or a controller.
- `RelayEnter`, a one-shot fade-and-rise for new list items, used by sent bubbles.

## 8. Formatting (`core/ui/formatting/`, Upd)

- `relayTimestampLabel` (chat-row time):
  - today: the clock time, as in `relayClockLabel`
  - yesterday: "Yesterday" (ARB)
  - within the last 6 days: `EEE`
  - same year: `MMMd`
  - otherwise: `yMMMd`
- `relayDayLabel` (date chip): "Today" / "Yesterday" (ARB), within 6 days `EEEE`, same year `MMMMd`, otherwise `yMMMMd`.
- `relayFullDateLabel` (start of a chat): always `yMMMMd`.
- `relayClockLabel`: the clock time on the phone's 12- or 24-hour setting, whatever the language:
  - 24 hours: `Hm`
  - 12 hours: `jm`, or `h:mm a` when the language's own `jm` is a 24-hour one
- `relayTimestampLabel` and `relayClockLabel` require `use24HourFormat`. Screens pass `MediaQuery.alwaysUse24HourFormatOf(context)`. The spoken labels use the same text. Day and date formats don't change with it.
- All use the device locale and time zone (UID-015). Confirmed messages use the server timestamps.

## 9. Golden pipeline

- **Location:** `test/core/ui/goldens/`. Files are named `{light|dark|text200}_<name>.png`.
- **Whole screens:** `test/features/<feature>/presentation/goldens/`, drawn by `test/support/screen_goldens.dart` from the real app with fakes and sample data from a past year. Files are named `screens/{light|dark}_<scene>_<view>.png`. The views are 392x800 for every scene; sign in, code entry, a conversation and You also get 360x640 at 100% and 200% text, and with the keyboard up where there is a field. Off Linux the scenes must still lay out, but their pixels are not compared.
- **Fonts in goldens:** `setUpAll` loads the bundled TTFs with `FontLoader` from `assets/fonts/`, so the goldens show real Sora and Inter, not Ahem boxes. Assert that this happens once, in the helper.
- **Linux-owned:** never update on macOS. Regenerate with `update-goldens.yml` or in a Linux container (P1 §Goldens) and verify in CI.

## 10. Shared redesign parts

- `RelayHero` uses the area fill and end fill, its foreground, large radius and padded content (12 dp at the sides instead of 24 from 150% text). On it the focus ring has the foreground of the area, and an outlined `RelayButton` stands on `surfaceContainerLow` in `onSurface`.
- `RelayFeatureIcon` is a decorative 56 dp tile at the start edge, using a supplied role pair.
- `RelayStepHeader` can show a back control and a single spoken progress label.
- `RelayJourney` displays three named steps with checks, numbers and connecting lines; it stacks from 130% text or below 88 dp per step. Callers provide localized state descriptions.
- `RelayIllustration.handoff` (two speech bubbles and a baton) and `.memeCards` (three fanned picture cards) use the `art` colours.

- `RelayChoiceRow` supports radio and check choices; `RelayChoiceChip` provides the compact check choice, and with `expand` one that fills its place like a button. Both use `primaryContainer`, a 2 dp `primary` border and a mark when selected, and an `outline` border otherwise.
- `RelayButton.explanation` adds small text below the button to its semantic reading. Keyboard focus uses the `focusRing` role with a 2 dp gap.
- `RelaySheet` reserves 24 dp plus the bottom system inset, or 24 dp above the keyboard. Chat lists reserve space for the FAB with or without the navigation bar.
- `RelayReportSheet.show<T>` asks for the reason of a report. A tap marks one, the next button wakes up then, and the caller gets the reason or null; the sheet sends nothing. `RelayReportSentPage` is the page after it: a finished mark, a heading, what happened, lines with an icon, and one button. Both get every text and callback from the feature that reports (ADR-072).
- Goldens: `report_sheet`, `report_sent`, `hero`, `feature_icon`, `journey_1` to `journey_3`, `step_header_back`, `handoff_and_meme_cards`, `choice_rows_and_chips`, `choice_chips_expanded`, `button_explanation`, `section`, `settings_row` and `sheet`.
