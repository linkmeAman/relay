import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_illustration.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/brand/relay_meme_icon.dart';
import 'package:relay/core/ui/brand/relay_wordmark.dart';
import 'package:relay/core/ui/components/relay_feature_icon.dart';
import 'package:relay/core/ui/components/relay_hero.dart';
import 'package:relay/core/ui/components/relay_journey.dart';
import 'package:relay/core/ui/components/relay_app_bar.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_card_slice.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_choice.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';
import 'package:relay/core/ui/components/relay_connection_banner.dart';
import 'package:relay/core/ui/components/relay_date_chip.dart';
import 'package:relay/core/ui/components/relay_dialog.dart';
import 'package:relay/core/ui/components/relay_empty_view.dart';
import 'package:relay/core/ui/components/relay_error_view.dart';
import 'package:relay/core/ui/components/relay_fab.dart';
import 'package:relay/core/ui/components/relay_icon_button.dart';
import 'package:relay/core/ui/components/relay_loading_view.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/core/ui/components/relay_report_sent_page.dart';
import 'package:relay/core/ui/components/relay_report_sheet.dart';
import 'package:relay/core/ui/components/relay_search_field.dart';
import 'package:relay/core/ui/components/relay_section.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/core/ui/components/relay_snackbar.dart';
import 'package:relay/core/ui/components/relay_status_icon.dart';
import 'package:relay/core/ui/components/relay_step_header.dart';
import 'package:relay/core/ui/components/relay_step_progress.dart';
import 'package:relay/core/ui/components/relay_text_field.dart';
import 'package:relay/core/ui/components/relay_unread_divider.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';
import 'package:relay/core/ui/tokens/relay_size.dart';

import 'golden_harness.dart';

const _gap = SizedBox(height: 8, width: 8);

Widget _column(List<Widget> children) => Column(
  mainAxisSize: MainAxisSize.min,
  crossAxisAlignment: CrossAxisAlignment.stretch,
  children: [
    for (final (index, child) in children.indexed) ...[
      if (index > 0) _gap,
      child,
    ],
  ],
);

RelayMessageBubble _bubble(
  String text, {
  required bool outgoing,
  RelayMessageStatus status = RelayMessageStatus.read,
  RelayBubblePosition position = RelayBubblePosition.single,
  bool parked = false,
}) => RelayMessageBubble(
  text: parked ? null : text,
  time: '09:41',
  outgoing: outgoing,
  status: status,
  statusLabel: status.name,
  retryLabel: 'Not sent · Tap for options',
  removedLabel: 'Message deleted',
  senderLabel: outgoing ? 'You' : '@asha',
  parked: parked,
  position: position,
  onRetry: status == RelayMessageStatus.failed ? _noop : null,
);

Future<void> _tapOpen(WidgetTester tester) async {
  await tester.tap(find.text('Open'));
  await tester.pump();
}

Widget _opener(void Function(BuildContext context) open) => Builder(
  builder: (context) => Align(
    alignment: Alignment.centerLeft,
    child: RelayButton(label: 'Open', onPressed: () => open(context)),
  ),
);

/// Every `design/11` component, as it appears on a screen (UIA-040, UID-040).
final Map<String, GoldenCase> components = {
  'hero': GoldenCase(
    () => Builder(
      builder: (context) => RelayHero(
        colors: RelaySemanticColors.of(context).areaYou,
        child: const Text('Your space'),
      ),
    ),
  ),
  'feature_icon': GoldenCase(
    () => _column([
      Builder(
        builder: (context) => RelayFeatureIcon(
          icon: Icons.person,
          colors: RelaySemanticColors.of(context).stepNow,
        ),
      ),
    ]),
    hasText: false,
  ),
  for (var step = 1; step <= 3; step++)
    'journey_$step': GoldenCase(
      () => RelayJourney(
        steps: const ['Sort memes', 'We look', 'Meet'],
        step: step,
        doneLabel: 'Done',
        nowLabel: 'Current',
        upcomingLabel: 'Upcoming',
      ),
    ),
  'step_header_back': GoldenCase(
    () => const RelayStepHeader(
      title: 'Your details',
      step: 2,
      stepCount: 4,
      onBack: _noop,
    ),
  ),
  'handoff_and_meme_cards': GoldenCase(
    () => const Wrap(
      children: [
        RelayIllustration(kind: RelayIllustrationKind.handoff, size: 96),
        RelayIllustration(kind: RelayIllustrationKind.handoff, size: 160),
        RelayIllustration(kind: RelayIllustrationKind.memeCards, size: 96),
      ],
    ),
    hasText: false,
  ),
  'choice_rows_and_chips': GoldenCase(
    () => _column([
      const RelayChoiceRow(label: 'One', selected: true, onTap: _noop),
      const RelayChoiceRow(label: 'Two', selected: false, onTap: _noop),
      const RelayChoiceRow(
        label: 'Check',
        selected: true,
        multiple: true,
        onTap: _noop,
      ),
      Wrap(
        spacing: 8,
        children: const [
          RelayChoiceChip(label: 'Chosen', selected: true, onTap: _noop),
          RelayChoiceChip(label: 'Other', selected: false, onTap: _noop),
        ],
      ),
    ]),
  ),
  'choice_chips_expanded': GoldenCase(
    () => _column([
      const RelayChoiceChip(
        label: 'In 1 hour',
        selected: false,
        expand: true,
        onTap: _noop,
      ),
      const RelayChoiceChip(
        label: 'This evening',
        selected: true,
        expand: true,
        onTap: _noop,
      ),
    ]),
  ),
  'button_explanation': GoldenCase(
    () => const RelayButton(
      label: 'Continue',
      explanation: 'You can change this later.',
      onPressed: _noop,
    ),
  ),
  'navigation_bar': GoldenCase(
    () => Builder(
      builder: (context) {
        final colors = RelaySemanticColors.of(context);
        RelayNavBar bar(int selected, int count) => RelayNavBar(
          selectedIndex: selected,
          onSelected: (_) {},
          items: [
            RelayNavItem(
              icon: const Icon(Icons.chat_bubble_outline_rounded),
              selectedIcon: const Icon(Icons.chat_bubble_rounded),
              label: 'Chats',
              semantics: 'Chats',
              area: colors.areaChats,
              count: count,
            ),
            RelayNavItem(
              icon: const RelayMemeIcon(),
              selectedIcon: const RelayMemeIcon(filled: true),
              label: 'Memes',
              semantics: 'Memes',
              area: colors.areaMemes,
            ),
            RelayNavItem(
              icon: const Icon(Icons.person_outline_rounded),
              selectedIcon: const Icon(Icons.person_rounded),
              label: 'You',
              semantics: 'You',
              area: colors.areaYou,
            ),
          ],
        );
        return _column([bar(1, 3), bar(0, 100)]);
      },
    ),
  ),
  // §1 Actions
  'button_primary': GoldenCase(
    () => RelayButton(label: 'Continue', onPressed: _noop),
  ),
  'button_variants': GoldenCase(
    () => _column([
      RelayButton(label: 'Primary', onPressed: _noop),
      RelayButton(
        label: 'Tonal',
        variant: RelayButtonVariant.tonal,
        onPressed: _noop,
      ),
      RelayButton(
        label: 'Outlined',
        variant: RelayButtonVariant.outlined,
        onPressed: _noop,
      ),
      RelayButton(
        label: 'Text',
        variant: RelayButtonVariant.text,
        onPressed: _noop,
      ),
      RelayButton(
        label: 'Sign out',
        variant: RelayButtonVariant.destructive,
        onPressed: _noop,
      ),
    ]),
  ),
  'button_large': GoldenCase(
    () => RelayButton(
      label: 'Create account',
      size: RelayButtonSize.large,
      expand: true,
      onPressed: _noop,
    ),
  ),
  'button_loading': GoldenCase(
    () => RelayButton(label: 'Sending', loading: true, onPressed: _noop),
  ),
  'button_icon': GoldenCase(
    () => RelayButton(
      label: 'New chat',
      icon: Icons.edit_rounded,
      onPressed: _noop,
    ),
  ),
  'button_disabled': GoldenCase(
    () => _column(const [
      RelayButton(label: 'Continue'),
      RelayButton(label: 'Outlined', variant: RelayButtonVariant.outlined),
    ]),
  ),
  'fab_extended': GoldenCase(
    () => const Align(
      alignment: Alignment.centerRight,
      child: RelayFab(
        label: 'New chat',
        icon: Icons.edit_rounded,
        onPressed: _noop,
      ),
    ),
  ),
  'fab_collapsed': GoldenCase(
    () => const Align(
      alignment: Alignment.centerRight,
      child: RelayFab(
        label: 'New chat',
        icon: Icons.edit_rounded,
        onPressed: _noop,
        extended: false,
      ),
    ),
    hasText: false,
  ),
  'icon_button': GoldenCase(
    () => const Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        RelayIconButton(
          icon: Icons.more_vert_rounded,
          tooltip: 'More',
          onPressed: _noop,
        ),
        RelayIconButton(
          icon: Icons.send_rounded,
          tooltip: 'Send',
          onPressed: _noop,
          style: RelayIconButtonStyle.filled,
        ),
        RelayIconButton(
          icon: Icons.content_paste_rounded,
          tooltip: 'Paste',
          onPressed: _noop,
          style: RelayIconButtonStyle.tonal,
        ),
      ],
    ),
    hasText: false,
  ),
  'avatar_button': GoldenCase(
    () => const Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        RelayAvatarButton(handle: 'asha', tooltip: 'You', onPressed: _noop),
        RelayAvatarButton(handle: null, tooltip: 'You', onPressed: _noop),
      ],
    ),
  ),

  // §2 Inputs
  'text_field': GoldenCase(
    () => RelayTextField(
      label: 'Username',
      prefixText: '@',
      controller: TextEditingController(text: 'asha'),
    ),
  ),
  'text_field_focused': GoldenCase(
    () => RelayTextField(
      label: 'Email',
      hint: 'you@example.com',
      autofocus: true,
      controller: TextEditingController(),
    ),
  ),
  'text_field_error': GoldenCase(
    () => RelayTextField(
      label: 'Username',
      error: 'Use 3–32 letters, numbers or underscores.',
      controller: TextEditingController(text: 'AL'),
    ),
  ),
  'text_field_password': GoldenCase(
    () => RelayTextField(
      label: 'Password',
      obscureText: true,
      showPasswordLabel: 'Show password',
      hidePasswordLabel: 'Hide password',
      controller: TextEditingController(text: 'correct horse'),
    ),
  ),
  'text_field_multiline': GoldenCase(
    () => RelayTextField(
      label: 'Message',
      minLines: 3,
      maxLines: 5,
      controller: TextEditingController(
        text: 'Running late.\nSave me a seat by the window?',
      ),
    ),
  ),
  'code_empty': GoldenCase(
    () => RelayCodeField(
      controller: TextEditingController(),
      onCompleted: (_) {},
      autofocus: false,
      semanticsLabel: '6-digit code',
    ),
    hasText: false,
  ),
  'code_partial': GoldenCase(
    () => RelayCodeField(
      controller: TextEditingController(text: '482'),
      onCompleted: (_) {},
      semanticsLabel: '6-digit code',
    ),
  ),
  'code_full': GoldenCase(
    () => RelayCodeField(
      controller: TextEditingController(text: '482913'),
      onCompleted: (_) {},
      autofocus: false,
      semanticsLabel: '6-digit code',
    ),
  ),
  'code_error': GoldenCase(
    () => RelayCodeField(
      controller: TextEditingController(text: '482913'),
      onCompleted: (_) {},
      autofocus: false,
      error: "That code didn't match. Check the email and try again.",
      semanticsLabel: '6-digit code',
    ),
  ),
  'search_empty': GoldenCase(
    () => RelaySearchField(
      controller: TextEditingController(),
      hint: 'Username',
      prefixText: '@',
      autofocus: false,
    ),
  ),
  'search_filled': GoldenCase(
    () => RelaySearchField(
      controller: TextEditingController(text: 'asha'),
      hint: 'Username',
      prefixText: '@',
      autofocus: false,
    ),
  ),

  // §3 Feedback and status
  'banners': GoldenCase(
    () => _column(const [
      RelayBanner(message: 'Syncing messages', kind: RelayBannerKind.info),
      RelayBanner(message: 'Email verified', kind: RelayBannerKind.success),
      RelayBanner(
        message: 'Device limit reached',
        kind: RelayBannerKind.warning,
      ),
      RelayBanner(
        message: "That password didn't match.",
        kind: RelayBannerKind.error,
      ),
    ]),
  ),
  'banner_action': GoldenCase(
    () => const RelayBanner(
      message: "Can't reach the server.",
      kind: RelayBannerKind.error,
      actionLabel: 'Retry',
      onAction: _noop,
    ),
  ),
  'banner_action_disabled': GoldenCase(
    () => const RelayBanner(
      message: 'Offline · showing saved details',
      kind: RelayBannerKind.info,
      actionLabel: 'Retry',
      onAction: _noop,
      actionEnabled: false,
    ),
  ),
  'connection_connecting': GoldenCase(
    () => const RelayConnectionBanner(
      phase: RelayConnectionPhase.connecting,
      notLiveFor: Duration(seconds: 5),
      connectingLabel: 'Connecting…',
      updatingLabel: 'Updating…',
      offlineLabel: 'Offline',
    ),
  ),
  'connection_offline': GoldenCase(
    () => const RelayConnectionBanner(
      phase: RelayConnectionPhase.offline,
      notLiveFor: Duration(seconds: 5),
      connectingLabel: 'Connecting…',
      updatingLabel: 'Updating…',
      offlineLabel: 'Offline',
    ),
  ),
  // A resync that waits for a server update: its own icon, and a label long
  // enough to wrap (ADR-029, UID-040).
  'connection_server_update_needed': GoldenCase(
    () => const RelayConnectionBanner(
      phase: RelayConnectionPhase.serverUpdateNeeded,
      notLiveFor: Duration(seconds: 5),
      connectingLabel: 'Connecting…',
      updatingLabel: 'Updating…',
      offlineLabel: 'Offline',
      serverUpdateLabel:
          'This server needs an update to finish syncing. '
          'Ask its owner to update it.',
    ),
  ),
  'receipt_bubbles': GoldenCase(
    () => _column([
      _bubble(
        'Delivered',
        outgoing: true,
        status: RelayMessageStatus.delivered,
      ),
      _bubble('Read', outgoing: true, status: RelayMessageStatus.read),
    ]),
  ),
  'status_icons': GoldenCase(
    () => Builder(
      builder: (context) {
        final colors = RelaySemanticColors.of(context);
        Widget row(Color background, Color meta) => Container(
          color: background,
          padding: const EdgeInsets.all(8),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              for (final status in RelayMessageStatus.values) ...[
                RelayStatusIcon(
                  status: status,
                  semanticsLabel: status.name,
                  color: meta,
                ),
                _gap,
              ],
            ],
          ),
        );
        return _column([
          row(colors.bubbleOutgoing, colors.bubbleOutgoingMeta),
          row(colors.bubbleIncoming, colors.bubbleIncomingMeta),
        ]);
      },
    ),
    hasText: false,
  ),
  'badge': GoldenCase(
    () => const Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        RelayBadge(count: 1, semanticsLabel: '1 unread'),
        _gap,
        RelayBadge(count: 12, semanticsLabel: '12 unread'),
        _gap,
        RelayBadge(count: 120, semanticsLabel: '120 unread'),
      ],
    ),
  ),
  'loading_view': GoldenCase(
    () => const RelayLoadingView(label: 'Loading your chats'),
  ),
  'loading_compact': GoldenCase(
    () => const RelayLoadingView(label: 'Sending…', compact: true),
  ),
  'empty_view': GoldenCase(
    () => const RelayEmptyView(
      illustration: RelayIllustrationKind.emptyChats,
      title: 'No chats yet',
      message: "Your first one's a tap away.",
    ),
  ),
  'empty_view_action': GoldenCase(
    () => RelayEmptyView(
      illustration: RelayIllustrationKind.emptyChats,
      title: 'No chats yet',
      message: "Your first one's a tap away.",
      action: RelayButton(label: 'Start a chat', onPressed: _noop),
    ),
  ),
  'error_view': GoldenCase(
    () => const RelayErrorView(
      title: "Can't connect",
      message: 'Check your connection and try again.',
      onRetry: _noop,
      retryLabel: 'Try again',
    ),
  ),
  'error_view_permanent': GoldenCase(
    () => const RelayErrorView(message: 'This link has expired.'),
  ),
  'snackbar': GoldenCase(
    () => _opener(
      (context) => RelaySnackbar.show(
        context,
        message: 'Device removed',
        actionLabel: 'Undo',
        onAction: _noop,
      ),
    ),
    open: _tapOpen,
  ),

  // §4 Structure
  'app_bar': GoldenCase(() => const RelayAppBar(title: Text('Chats'))),
  'app_bar_subtitle': GoldenCase(
    () => RelayAppBar(
      leading: BackButton(onPressed: _noop),
      title: const Text('Asha Rao'),
      subtitle: '@asha',
      actions: const [
        RelayIconButton(
          icon: Icons.more_vert_rounded,
          tooltip: 'More',
          onPressed: _noop,
        ),
      ],
    ),
  ),
  'step_header': GoldenCase(
    () => const RelayStepHeader(
      title: 'Pick your username',
      body: 'This is how friends find you. You can’t change it later.',
    ),
  ),
  'step_header_progress': GoldenCase(
    () => const RelayStepHeader(
      title: "What's your email?",
      body: "We'll send a 6-digit code to check it's you.",
      step: 2,
      stepCount: 3,
      stepLabel: 'Step 2 of 3',
    ),
  ),
  'step_progress': GoldenCase(
    () => const RelayStepProgress(
      step: 1,
      count: 3,
      semanticsLabel: 'Step 1 of 3',
    ),
    hasText: false,
  ),
  'section': GoldenCase(
    () => const RelaySection(
      title: 'Account',
      children: [
        RelaySettingsRow(
          title: 'Devices',
          icon: Icons.devices_rounded,
          chevron: true,
          onTap: _noop,
        ),
        RelaySettingsRow(
          title: 'Server',
          subtitle: 'relay.example.com',
          icon: Icons.dns_rounded,
          onTap: _noop,
        ),
      ],
    ),
  ),
  'settings_row': GoldenCase(
    () => _column(const [
      RelaySettingsRow(
        title: 'Notifications',
        subtitle: 'On',
        icon: Icons.notifications_rounded,
        chevron: true,
        onTap: _noop,
      ),
      RelaySettingsRow(
        title: 'Sign out',
        icon: Icons.logout_rounded,
        destructive: true,
        onTap: _noop,
      ),
    ]),
  ),
  'sheet': GoldenCase(
    () => _opener(
      (context) => RelaySheet.show<void>(
        context,
        title: 'Server',
        child: const Text('Relay connects to relay.example.com.'),
      ),
    ),
    open: _tapOpen,
  ),
  'dialog': GoldenCase(
    () => _opener(
      (context) => RelayDialog.confirm(
        context,
        title: 'Sign out?',
        body: "You'll need your password to sign back in.",
        confirmLabel: 'Sign out',
        cancelLabel: 'Cancel',
        destructive: true,
      ),
    ),
    open: _tapOpen,
  ),
  'report_sheet': GoldenCase(
    () => _opener(
      (context) => RelayReportSheet.show<int>(
        context,
        title: 'Why do you report this person?',
        intro: 'Choose a reason. Nothing is sent yet.',
        reasons: const [
          RelayReportReason(1, 'Spam or advertising'),
          RelayReportReason(2, 'Something else'),
        ],
        nextLabel: 'Continue',
        cancelLabel: 'Cancel',
      ),
    ),
    open: _tapOpen,
  ),
  'report_sent': GoldenCase(
    () => const SizedBox(
      height: 560,
      child: RelayReportSentPage(
        title: 'Report',
        heading: 'Report sent',
        body: 'This person is blocked. They are not told.',
        lines: [
          (Icons.schedule_rounded, 'We look at your report.'),
          (Icons.phone_rounded, 'In danger? Call your emergency number.'),
        ],
        actionLabel: 'Back',
        onAction: _noop,
      ),
    ),
  ),
  // §5 Chat building blocks
  'avatar': GoldenCase(
    () => _column([
      Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final size in RelayAvatarSize.all) ...[
            RelayAvatar(handle: 'asha', size: size),
            _gap,
          ],
        ],
      ),
      // Handles that land on each of the six palette entries.
      Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final handle in _paletteHandles) ...[
            RelayAvatar(handle: handle, size: RelayAvatarSize.md),
            _gap,
          ],
        ],
      ),
    ]),
    hasText: false,
  ),
  'chat_row': GoldenCase(
    () => const RelayChatRow(
      handle: 'asha',
      title: '@asha',
      preview: 'See you at 12',
      previewKind: RelayPreviewKind.peer,
      time: '09:41',
      semanticsLabel: '@asha, Yesterday, See you at 12',
      onTap: _noop,
    ),
  ),
  'chat_row_unread': GoldenCase(
    () => const RelayChatRow(
      handle: 'asha',
      title: '@asha',
      preview: 'Are we still on for lunch?',
      previewKind: RelayPreviewKind.peer,
      time: '09:41',
      unreadCount: 2,
      semanticsLabel: '@asha, 2 unread, 09:41, Are we still on for lunch?',
      onTap: _noop,
    ),
  ),
  'chat_row_self_pending': GoldenCase(
    () => const RelayChatRow(
      handle: 'bob',
      title: '@bob',
      preview: 'On my way',
      previewKind: RelayPreviewKind.self,
      previewStatus: RelayMessageStatus.pending,
      time: '09:42',
      semanticsLabel: '@bob, 09:42, You: On my way',
      onTap: _noop,
    ),
  ),
  'chat_row_failed': GoldenCase(
    () => const RelayChatRow(
      handle: 'bob',
      title: '@bob',
      preview: 'On my way',
      previewKind: RelayPreviewKind.failed,
      previewStatus: RelayMessageStatus.failed,
      time: '09:42',
      semanticsLabel: '@bob, 09:42, Not sent',
      onTap: _noop,
    ),
  ),
  'chat_row_draft': GoldenCase(
    () => const RelayChatRow(
      handle: 'bob',
      title: '@bob',
      preview: 'I will bring the tickets, so you only have to come',
      previewKind: RelayPreviewKind.draft,
      time: '09:42',
      semanticsLabel: '@bob, 09:42, Draft: I will bring the tickets',
      onTap: _noop,
    ),
  ),
  'chat_row_parked': GoldenCase(
    () => const RelayChatRow(
      handle: 'carol_w',
      title: '@carol_w',
      previewKind: RelayPreviewKind.parked,
      time: 'Mon',
      semanticsLabel: '@carol_w, Mon, Message deleted',
      onTap: _noop,
    ),
  ),
  // One, two and three rows in a card.
  'card_slices': GoldenCase(
    () => _column([
      for (final names in const [
        ['asha'],
        ['asha', 'bob'],
        ['asha', 'bob', 'carol_w'],
      ])
        Column(
          children: [
            for (final (index, name) in names.indexed)
              RelayCardSlice(
                index: index,
                length: names.length,
                child: RelaySettingsRow(title: '@$name'),
              ),
          ],
        ),
    ]),
  ),
  // The longest name and date wrap instead of being cut at 200% text.
  'chat_row_long_unread': GoldenCase(
    () => const RelayChatRow(
      handle: 'wilhelmina_montgomery_waterhouse',
      title: '@wilhelmina_montgomery_waterhouse',
      preview: 'Are we still on for lunch?',
      previewKind: RelayPreviewKind.peer,
      time: 'Dec 25, 2025',
      unreadCount: 120,
      semanticsLabel: '@wilhelmina_montgomery_waterhouse, 120 unread',
      onTap: _noop,
    ),
  ),
  'bubbles': GoldenCase(
    () => _column([
      _bubble('Are we still on for lunch?', outgoing: false),
      _bubble('Yes, see you at 12', outgoing: true),
      _bubble(
        'Booking a table',
        outgoing: true,
        status: RelayMessageStatus.pending,
      ),
      _bubble('On my way', outgoing: true, status: RelayMessageStatus.failed),
      _bubble('', outgoing: false, parked: true),
    ]),
  ),
  'bubble_group': GoldenCase(
    () => _column([
      for (final position in [
        RelayBubblePosition.first,
        RelayBubblePosition.middle,
        RelayBubblePosition.last,
      ])
        _bubble(
          'Incoming ${position.name}',
          outgoing: false,
          position: position,
        ),
      for (final position in [
        RelayBubblePosition.first,
        RelayBubblePosition.middle,
        RelayBubblePosition.last,
      ])
        _bubble(
          'Outgoing ${position.name}',
          outgoing: true,
          position: position,
          status: RelayMessageStatus.delivered,
        ),
    ]),
  ),
  'bubble_long_failed': GoldenCase(
    () => _bubble(
      'A long message with a link https://example.com and emoji 👋',
      outgoing: true,
      status: RelayMessageStatus.failed,
    ),
  ),
  'date_chip': GoldenCase(() => const RelayDateChip(label: 'Yesterday')),
  'unread_divider': GoldenCase(
    () => const RelayUnreadDivider(label: 'New messages'),
  ),

  // §6 Brand
  'brand_mark': GoldenCase(
    () => const Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        RelayMark(size: 24),
        _gap,
        RelayMark(size: 48),
        _gap,
        RelayMark(size: 96),
      ],
    ),
    hasText: false,
  ),
  'wordmark': GoldenCase(
    () => const Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        RelayWordmark(height: 32),
        _gap,
        RelayWordmark(height: 24, withMark: false),
      ],
    ),
  ),
  'illustrations': GoldenCase(
    () => Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final kind in RelayIllustrationKind.values)
          RelayIllustration(kind: kind, size: RelaySize.illustrationCompact),
      ],
    ),
    hasText: false,
  ),
};

/// One handle per avatar palette entry, in palette order (FNV-1a mod 6).
const List<String> _paletteHandles = [
  'priya',
  'ravi',
  'asha',
  'eve',
  'mia',
  'alice',
];

void _noop() {}

void main() {
  setUpAll(loadGoldenFonts);

  test('the bundled fonts load once, from assets/fonts', () async {
    await loadGoldenFonts();
    expect(goldenFontLoads, 1);
    expect(goldenFontFamilies.keys, containsAll(<String>['Sora', 'Inter']));
  });

  test('every palette entry has a sample handle', () {
    expect(
      [
        for (final handle in _paletteHandles)
          RelayAvatar.paletteIndexOf(handle),
      ],
      [0, 1, 2, 3, 4, 5],
    );
  });

  for (final variant in GoldenVariant.values) {
    group('components in ${variant.name}', () {
      for (final MapEntry(key: name, value: scene) in components.entries) {
        if (variant == GoldenVariant.text200 && !scene.hasText) continue;
        testWidgets(
          name,
          (tester) => expectComponentGolden(tester, name, scene, variant),
        );
      }
    });
  }
}
