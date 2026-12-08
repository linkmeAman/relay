import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_connection_banner.dart';
import 'package:relay/core/ui/components/relay_date_separator.dart';
import 'package:relay/core/ui/components/relay_empty_view.dart';
import 'package:relay/core/ui/components/relay_header.dart';
import 'package:relay/core/ui/components/relay_error_view.dart';
import 'package:relay/core/ui/components/relay_list_tile.dart';
import 'package:relay/core/ui/components/relay_loading_view.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/components/relay_text_field.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

/// The design-system components, as they appear on a screen (UIA-040).
final Map<String, Widget Function()> components = {
  'button_primary': () => RelayButton(label: 'Continue', onPressed: () {}),
  'button_variants': () => Column(
    mainAxisSize: MainAxisSize.min,
    children: [
      RelayButton(label: 'Primary', onPressed: () {}),
      const SizedBox(height: 8),
      RelayButton(
        label: 'Secondary',
        variant: RelayButtonVariant.secondary,
        onPressed: () {},
      ),
      const SizedBox(height: 8),
      RelayButton(
        label: 'Text',
        variant: RelayButtonVariant.text,
        onPressed: () {},
      ),
    ],
  ),
  'button_loading': () =>
      RelayButton(label: 'Sending', loading: true, onPressed: () {}),
  'button_icon': () =>
      RelayButton(label: 'New chat', icon: Icons.add, onPressed: () {}),
  'text_field': () => SizedBox(
    width: 280,
    child: RelayTextField(
      label: 'Handle',
      controller: TextEditingController(text: 'alice'),
    ),
  ),
  'text_field_password': () => SizedBox(
    width: 280,
    child: RelayTextField(
      label: 'Password',
      obscureText: true,
      showPasswordLabel: 'Show password',
      hidePasswordLabel: 'Hide password',
      controller: TextEditingController(text: 'correct horse'),
    ),
  ),
  'text_field_error': () => SizedBox(
    width: 280,
    child: RelayTextField(
      label: 'Handle',
      error: 'Use 3-32 letters, numbers or underscores',
      controller: TextEditingController(text: 'AL'),
    ),
  ),
  'banners': () => Column(
    mainAxisSize: MainAxisSize.min,
    children: const [
      RelayBanner(message: 'Syncing messages', kind: RelayBannerKind.info),
      SizedBox(height: 8),
      RelayBanner(message: 'Email verified', kind: RelayBannerKind.success),
      SizedBox(height: 8),
      RelayBanner(
        message: 'Device limit reached',
        kind: RelayBannerKind.warning,
      ),
      SizedBox(height: 8),
      RelayBanner(
        message: 'Wrong handle or password.',
        kind: RelayBannerKind.error,
      ),
    ],
  ),
  'header': () => const RelayHeader(
    appName: 'Relay',
    title: 'Sign in',
    subtitle: 'Private one-to-one messaging.',
  ),
  'loading_view': () => const RelayLoadingView(label: 'Loading your chats'),
  'empty_view': () => RelayEmptyView(
    icon: Icons.forum_outlined,
    title: 'No chats yet',
    message: 'Start a conversation with a handle.',
    action: RelayButton(label: 'Start a chat', onPressed: () {}),
  ),
  'error_view': () => RelayErrorView(
    message: 'Cannot reach the server. Check the address and your connection.',
    onRetry: () {},
    retryLabel: 'Retry',
  ),
  'error_view_permanent': () =>
      const RelayErrorView(message: 'Wrong handle or password.'),
  'avatar': () => const Row(
    mainAxisSize: MainAxisSize.min,
    children: [
      RelayAvatar(handle: 'alice'),
      SizedBox(width: 8),
      RelayAvatar(handle: 'bob'),
      SizedBox(width: 8),
      RelayAvatar(handle: '@carol_w'),
    ],
  ),
  'list_tile': () => RelayListTile(
    handle: 'alice',
    title: 'alice',
    subtitle: 'See you tomorrow',
    time: '09:41',
    onTap: () {},
  ),
  'connection_banner': () => const RelayConnectionBanner(
    connected: false,
    offlineFor: Duration(seconds: 5),
    message: 'Connecting…',
  ),
  'bubbles': () => Column(
    mainAxisSize: MainAxisSize.min,
    children: const [
      RelayMessageBubble(
        text: 'Are we still on for lunch?',
        time: '09:41',
        outgoing: false,
        status: RelayMessageStatus.read,
        statusLabel: 'Read',
        retryLabel: 'Tap to retry',
        removedLabel: 'This message was removed',
        senderLabel: 'alice',
      ),
      SizedBox(height: 8),
      RelayMessageBubble(
        text: 'Yes, see you at 12',
        time: '09:42',
        outgoing: true,
        status: RelayMessageStatus.delivered,
        statusLabel: 'Delivered',
        retryLabel: 'Tap to retry',
        removedLabel: 'This message was removed',
        senderLabel: 'You',
      ),
      SizedBox(height: 8),
      RelayMessageBubble(
        text: 'On my way',
        time: '09:43',
        outgoing: true,
        status: RelayMessageStatus.failed,
        statusLabel: 'Not sent',
        retryLabel: 'Tap to retry',
        removedLabel: 'This message was removed',
        senderLabel: 'You',
        onRetry: _noop,
      ),
      SizedBox(height: 8),
      RelayMessageBubble(
        time: '09:44',
        outgoing: false,
        status: RelayMessageStatus.read,
        statusLabel: 'Read',
        retryLabel: 'Tap to retry',
        removedLabel: 'This message was removed',
        parked: true,
      ),
    ],
  ),
  'date_separator': () => const RelayDateSeparator(label: 'Today'),
};

void _noop() {}

Future<void> expectComponentGolden(
  WidgetTester tester,
  String name, {
  bool dark = false,
  bool largeText = false,
  TextScaler textScaler = TextScaler.noScaling,
}) async {
  final variant = largeText
      ? 'text200'
      : dark
      ? 'dark'
      : 'light';
  await tester.pumpWidget(
    MaterialApp(
      // Pinned so the golden never depends on the machine's appearance.
      theme: AppTheme.light(),
      darkTheme: AppTheme.dark(),
      themeMode: dark ? ThemeMode.dark : ThemeMode.light,
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(textScaler: textScaler),
        child: child!,
      ),
      home: Scaffold(
        body: SingleChildScrollView(
          child: Center(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: components[name]!(),
            ),
          ),
        ),
      ),
    ),
  );
  await tester.pump();
  await expectLater(
    find.byType(MaterialApp),
    matchesGoldenFile('components/${variant}_$name.png'),
  );
}

void main() {
  group('components in light', () {
    for (final name in components.keys) {
      testWidgets(name, (tester) => expectComponentGolden(tester, name));
    }
  });

  group('components in dark', () {
    for (final name in components.keys) {
      testWidgets(
        name,
        (tester) => expectComponentGolden(tester, name, dark: true),
      );
    }
  });

  group('components at 200% text scale', () {
    for (final name in [
      'button_primary',
      'banners',
      'list_tile',
      'bubbles',
      'header',
    ]) {
      testWidgets(
        name,
        (tester) => expectComponentGolden(
          tester,
          name,
          largeText: true,
          textScaler: const TextScaler.linear(2),
        ),
      );
    }
  });
}
