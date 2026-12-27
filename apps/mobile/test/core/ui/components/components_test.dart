import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_async_view.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_connection_banner.dart';
import 'package:relay/core/ui/components/relay_empty_view.dart';
import 'package:relay/core/ui/components/relay_error_view.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_loading_view.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/components/relay_text_field.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

Widget wrap(Widget child, {TextScaler textScaler = TextScaler.noScaling}) {
  return MaterialApp(
    theme: AppTheme.forLook(RelayLook.fresh),
    builder: (context, inner) => MediaQuery(
      data: MediaQuery.of(context).copyWith(textScaler: textScaler),
      child: inner!,
    ),
    home: Scaffold(body: SingleChildScrollView(child: child)),
  );
}

void main() {
  group('tap targets (UID-008)', () {
    testWidgets('every button reaches 48dp', (tester) async {
      await tester.pumpWidget(
        wrap(
          const Column(
            children: [
              RelayButton(label: 'Primary', onPressed: noop),
              RelayButton(
                label: 'Secondary',
                variant: RelayButtonVariant.outlined,
                onPressed: noop,
              ),
              RelayButton(
                label: 'Text',
                variant: RelayButtonVariant.text,
                onPressed: noop,
              ),
              RelayButton(label: 'Icon', icon: Icons.add, onPressed: noop),
            ],
          ),
        ),
      );
      for (final button in tester.widgetList<RelayButton>(
        find.byType(RelayButton),
      )) {
        final size = tester.getSize(find.byWidget(button));
        expect(size.height, greaterThanOrEqualTo(48));
        expect(size.width, greaterThanOrEqualTo(48));
      }
    });

    testWidgets('the password toggle reaches 48dp', (tester) async {
      await tester.pumpWidget(
        wrap(
          RelayTextField(
            label: 'Password',
            obscureText: true,
            showPasswordLabel: 'Show password',
            hidePasswordLabel: 'Hide password',
            controller: TextEditingController(),
          ),
        ),
      );
      final toggle = tester.getSize(
        find.ancestor(
          of: find.byIcon(Icons.visibility_rounded),
          matching: find.byType(IconButton),
        ),
      );
      expect(toggle.height, greaterThanOrEqualTo(48));
      expect(toggle.width, greaterThanOrEqualTo(48));
    });
  });

  group('semantics (UID-009)', () {
    testWidgets('the password toggle has a labelled action', (tester) async {
      await tester.pumpWidget(
        wrap(
          RelayTextField(
            label: 'Password',
            obscureText: true,
            showPasswordLabel: 'Show password',
            hidePasswordLabel: 'Hide password',
            controller: TextEditingController(),
          ),
        ),
      );
      expect(find.byTooltip('Show password'), findsOneWidget);
      await tester.tap(find.byTooltip('Show password'));
      await tester.pump();
      expect(find.byTooltip('Hide password'), findsOneWidget);
    });

    testWidgets('the avatar is read as its handle', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(wrap(const RelayAvatar(handle: '@alice')));
      expect(find.bySemanticsLabel('@alice'), findsOneWidget);
      expect(find.text('AL'), findsOneWidget);
      semantics.dispose();
    });

    testWidgets('the loading view announces what it loads', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        wrap(const RelayLoadingView(label: 'Loading your chats')),
      );
      expect(find.bySemanticsLabel('Loading your chats'), findsOneWidget);
      semantics.dispose();
    });
  });

  group('message status (UID-019, UID-020)', () {
    Future<void> pumpBubble(
      WidgetTester tester, {
      required RelayMessageStatus status,
      bool parked = false,
      VoidCallback? onRetry,
    }) {
      return tester.pumpWidget(
        wrap(
          RelayMessageBubble(
            text: 'See you at 12',
            time: '09:41',
            outgoing: true,
            status: status,
            statusLabel: status.name,
            retryLabel: 'Tap to retry',
            removedLabel: 'This message was removed',
            parked: parked,
            onRetry: onRetry,
          ),
        ),
      );
    }

    testWidgets('pending is a clock and sent is one check', (tester) async {
      await pumpBubble(tester, status: RelayMessageStatus.pending);
      expect(find.byIcon(Icons.schedule_rounded), findsOneWidget);
      await pumpBubble(tester, status: RelayMessageStatus.sent);
      expect(find.byIcon(Icons.check_rounded), findsOneWidget);
    });

    testWidgets('delivered is two outlined checks and read two filled', (
      tester,
    ) async {
      await pumpBubble(tester, status: RelayMessageStatus.delivered);
      final delivered = tester.widget<Icon>(
        find.byIcon(Icons.done_all_rounded),
      );
      expect(delivered.fill, 0);

      await pumpBubble(tester, status: RelayMessageStatus.read);
      final read = tester.widget<Icon>(find.byIcon(Icons.done_all_rounded));
      expect(read.fill, 1);
    });

    testWidgets('a failed message offers tap to retry', (tester) async {
      var retried = 0;
      await pumpBubble(
        tester,
        status: RelayMessageStatus.failed,
        onRetry: () => retried += 1,
      );
      expect(find.text('Tap to retry'), findsOneWidget);
      await tester.tap(find.text('Tap to retry'));
      expect(retried, 1);
    });

    testWidgets('a parked message says it was removed', (tester) async {
      await pumpBubble(tester, status: RelayMessageStatus.read, parked: true);
      expect(find.text('This message was removed'), findsOneWidget);
      expect(find.byIcon(Icons.done_all_rounded), findsNothing);
    });
  });

  group('connection banner (UID-018)', () {
    Future<void> pumpBanner(WidgetTester tester, Duration offlineFor) {
      return tester.pumpWidget(
        wrap(
          RelayConnectionBanner(
            connected: false,
            offlineFor: offlineFor,
            message: 'Connecting…',
          ),
        ),
      );
    }

    testWidgets('stays hidden for the first two seconds', (tester) async {
      await pumpBanner(tester, const Duration(milliseconds: 1900));
      expect(find.text('Connecting…'), findsNothing);
    });

    testWidgets('appears after two seconds offline', (tester) async {
      await pumpBanner(tester, const Duration(seconds: 2));
      expect(find.text('Connecting…'), findsOneWidget);
    });

    testWidgets('never shows while connected', (tester) async {
      await tester.pumpWidget(
        wrap(
          const RelayConnectionBanner(
            connected: true,
            offlineFor: Duration(seconds: 30),
            message: 'Connecting…',
          ),
        ),
      );
      expect(find.text('Connecting…'), findsNothing);
    });
  });

  group('four canonical states (UID-017)', () {
    Widget asyncView({
      required bool loading,
      required bool hasError,
      String? data,
    }) {
      return RelayAsyncView<String>(
        loading: loading,
        hasError: hasError,
        data: data,
        loadingLabel: 'Loading',
        errorMessage: 'Something went wrong.',
        retryLabel: 'Retry',
        onRetry: hasError ? noop : null,
        builder: (context, value) => Text(value),
        empty: (value) => value.isEmpty,
        emptyBuilder: (context) => const RelayEmptyView(
          icon: Icons.inbox_outlined,
          title: 'Nothing here',
        ),
      );
    }

    testWidgets('loading', (tester) async {
      await tester.pumpWidget(wrap(asyncView(loading: true, hasError: false)));
      expect(find.byType(RelayLoadingView), findsOneWidget);
    });

    testWidgets('error offers retry only when retryable', (tester) async {
      await tester.pumpWidget(wrap(asyncView(loading: false, hasError: true)));
      expect(find.text('Something went wrong.'), findsOneWidget);
      expect(find.text('Retry'), findsOneWidget);

      await tester.pumpWidget(
        wrap(
          RelayAsyncView<String>(
            loading: false,
            hasError: true,
            data: null,
            loadingLabel: 'Loading',
            errorMessage: 'Wrong handle or password.',
            builder: (context, value) => Text(value),
          ),
        ),
      );
      expect(find.text('Retry'), findsNothing);
    });

    testWidgets('empty', (tester) async {
      await tester.pumpWidget(
        wrap(asyncView(loading: false, hasError: false, data: '')),
      );
      expect(find.text('Nothing here'), findsOneWidget);
    });

    testWidgets('data', (tester) async {
      await tester.pumpWidget(
        wrap(asyncView(loading: false, hasError: false, data: 'alice')),
      );
      expect(find.text('alice'), findsOneWidget);
    });
  });

  group('layout (UID-011)', () {
    for (final entry in _samples.entries) {
      final name = entry.key;
      final sample = entry.value;
      testWidgets('$name fits at 200% text scale', (tester) async {
        await tester.pumpWidget(
          wrap(sample(), textScaler: const TextScaler.linear(2)),
        );
        expect(tester.takeException(), isNull);
      });
    }
  });
}

void noop() {}

final Map<String, Widget Function()> _samples = {
  'banners': () => const Column(
    children: [
      RelayBanner(message: 'Syncing messages', kind: RelayBannerKind.info),
      RelayBanner(
        message: 'Device limit reached',
        kind: RelayBannerKind.warning,
      ),
    ],
  ),
  'bubbles': () => const RelayMessageBubble(
    text: 'Are we still on for lunch?',
    time: '09:41',
    outgoing: true,
    status: RelayMessageStatus.pending,
    statusLabel: 'Sending',
    retryLabel: 'Tap to retry',
    removedLabel: 'This message was removed',
  ),
  'error': () => RelayErrorView(
    message: 'Cannot reach the server. Check the address and your connection.',
    onRetry: noop,
    retryLabel: 'Retry',
  ),
};
