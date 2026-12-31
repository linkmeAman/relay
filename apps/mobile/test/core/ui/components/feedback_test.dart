import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_illustration.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_connection_banner.dart';
import 'package:relay/core/ui/components/relay_empty_view.dart';
import 'package:relay/core/ui/components/relay_error_view.dart';
import 'package:relay/core/ui/components/relay_loading_view.dart';
import 'package:relay/core/ui/components/relay_snackbar.dart';
import 'package:relay/core/ui/components/relay_status_icon.dart';
import 'package:relay/core/ui/tokens/relay_radius.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';

import 'harness.dart';

void main() {
  group('RelayBanner', () {
    const kinds = {
      RelayBannerKind.info: Icons.info_rounded,
      RelayBannerKind.success: Icons.check_circle_rounded,
      RelayBannerKind.warning: Icons.warning_rounded,
      RelayBannerKind.error: Icons.error_rounded,
    };

    BoxDecoration decorationOf(WidgetTester tester, String message) {
      return tester
              .widget<Container>(
                find
                    .ancestor(
                      of: find.text(message),
                      matching: find.byType(Container),
                    )
                    .first,
              )
              .decoration!
          as BoxDecoration;
    }

    testWidgets('each kind pairs its icon with its container', (tester) async {
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              for (final kind in RelayBannerKind.values)
                RelayBanner(message: kind.name, kind: kind),
            ],
          ),
        ),
      );
      final context = tester.element(find.byType(Column).first);
      final scheme = Theme.of(context).colorScheme;
      final semantic = RelaySemanticColors.of(context);
      final containers = {
        RelayBannerKind.info: scheme.secondaryContainer,
        RelayBannerKind.success: semantic.successContainer,
        RelayBannerKind.warning: scheme.tertiaryContainer,
        RelayBannerKind.error: scheme.errorContainer,
      };
      for (final MapEntry(key: kind, value: icon) in kinds.entries) {
        expect(
          find.descendant(
            of: find.widgetWithText(RelayBanner, kind.name),
            matching: find.byIcon(icon),
          ),
          findsOneWidget,
          reason: '${kind.name} has its icon',
        );
        final decoration = decorationOf(tester, kind.name);
        expect(decoration.color, containers[kind]);
        expect(decoration.borderRadius, BorderRadius.circular(RelayRadius.md));
      }
    });

    testWidgets('is a live region with its message', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          const RelayBanner(
            message: 'Device limit reached',
            kind: RelayBannerKind.warning,
          ),
        ),
      );
      expect(
        tester.getSemantics(find.byType(RelayBanner)),
        isSemantics(label: 'Device limit reached', isLiveRegion: true),
      );
      semantics.dispose();
    });

    testWidgets('the action is a text button on the right', (tester) async {
      var taps = 0;
      await tester.pumpWidget(
        harness(
          RelayBanner(
            message: 'Update available',
            kind: RelayBannerKind.info,
            actionLabel: 'Update',
            onAction: () => taps += 1,
          ),
        ),
      );
      final button = tester.widget<RelayButton>(find.byType(RelayButton));
      expect(button.variant, RelayButtonVariant.text);
      final message = tester.getRect(find.text('Update available'));
      final action = tester.getRect(find.byType(RelayButton));
      expect(action.left, greaterThanOrEqualTo(message.right));
      expect(action.height, greaterThanOrEqualTo(48));
      await tester.tap(find.text('Update'));
      expect(taps, 1);
    });

    testWidgets('a disabled action keeps its place and ignores taps', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      var taps = 0;
      Widget banner({required bool enabled}) => harness(
        RelayBanner(
          message: 'Update available',
          kind: RelayBannerKind.info,
          actionLabel: 'Update',
          onAction: () => taps += 1,
          actionEnabled: enabled,
        ),
      );
      await tester.pumpWidget(banner(enabled: true));
      final place = tester.getRect(find.byType(RelayBanner));
      final action = tester.getRect(find.byType(RelayButton));

      await tester.pumpWidget(banner(enabled: false));
      await tester.pumpAndSettle();
      expect(tester.getRect(find.byType(RelayBanner)), place);
      expect(tester.getRect(find.byType(RelayButton)), action);
      expect(
        tester.getSemantics(find.byType(TextButton)),
        isSemantics(
          label: 'Update',
          isButton: true,
          hasEnabledState: true,
          isEnabled: false,
        ),
      );
      await tester.tap(find.text('Update'), warnIfMissed: false);
      expect(taps, 0);
      semantics.dispose();
    });

    testWidgets('no action without a callback', (tester) async {
      await tester.pumpWidget(
        harness(
          const RelayBanner(
            message: 'Update available',
            kind: RelayBannerKind.info,
            actionLabel: 'Update',
          ),
        ),
      );
      expect(find.byType(RelayButton), findsNothing);
    });

    testWidgets('at 200% the action moves under the text (UID-011)', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              children: [
                const RelayBanner(
                  message: 'Messages will sync when you are back online',
                  kind: RelayBannerKind.info,
                ),
                RelayBanner(
                  message: 'This device was signed out on another phone',
                  kind: RelayBannerKind.error,
                  actionLabel: 'Sign in again',
                  onAction: noop,
                ),
              ],
            ),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
      final message = tester.getRect(
        find.text('This device was signed out on another phone'),
      );
      final action = tester.getRect(find.byType(RelayButton));
      expect(action.top, greaterThanOrEqualTo(message.bottom));
    });
  });

  group('RelayConnectionBanner', () {
    Widget banner(
      RelayConnectionPhase phase,
      Duration notLiveFor, {
      Duration threshold = const Duration(seconds: 2),
    }) {
      return RelayConnectionBanner(
        phase: phase,
        notLiveFor: notLiveFor,
        connectingLabel: 'Connecting…',
        updatingLabel: 'Updating…',
        offlineLabel: 'Offline',
        serverUpdateLabel: 'Server update needed',
        threshold: threshold,
      );
    }

    testWidgets('hidden while live, however long ago it dropped', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(banner(RelayConnectionPhase.live, const Duration(minutes: 5))),
      );
      await tester.pumpAndSettle();
      expect(find.text('Connecting…'), findsNothing);
      expect(find.byType(Icon), findsNothing);
      expect(tester.getSize(find.byType(RelayConnectionBanner)).height, 0);
    });

    testWidgets('hidden under the threshold (UID-018)', (tester) async {
      for (final phase in [
        RelayConnectionPhase.connecting,
        RelayConnectionPhase.updating,
        RelayConnectionPhase.offline,
        RelayConnectionPhase.serverUpdateNeeded,
      ]) {
        await tester.pumpWidget(
          harness(banner(phase, const Duration(milliseconds: 1999))),
        );
        await tester.pumpAndSettle();
        expect(find.byType(Text), findsNothing, reason: phase.name);
      }
    });

    testWidgets('honours a custom threshold', (tester) async {
      await tester.pumpWidget(
        harness(
          banner(
            RelayConnectionPhase.connecting,
            const Duration(seconds: 3),
            threshold: const Duration(seconds: 5),
          ),
        ),
      );
      expect(find.text('Connecting…'), findsNothing);
    });

    testWidgets('shows each phase with its label and icon', (tester) async {
      const expected = {
        RelayConnectionPhase.connecting: ('Connecting…', Icons.sync_rounded),
        RelayConnectionPhase.updating: ('Updating…', Icons.sync_rounded),
        RelayConnectionPhase.offline: ('Offline', Icons.cloud_off_rounded),
        RelayConnectionPhase.serverUpdateNeeded: (
          'Server update needed',
          Icons.dns_rounded,
        ),
      };
      for (final MapEntry(key: phase, value: (label, icon))
          in expected.entries) {
        await tester.pumpWidget(
          harness(banner(phase, const Duration(seconds: 2))),
        );
        await tester.pumpAndSettle();
        expect(find.text(label), findsOneWidget, reason: phase.name);
        final glyph = tester.widget<Icon>(find.byIcon(icon));
        expect(glyph.size, 16);
      }
    });

    testWidgets('a full-width strip, 32 dp at least, in secondaryContainer', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          banner(RelayConnectionPhase.connecting, const Duration(seconds: 9)),
        ),
      );
      await tester.pumpAndSettle();
      final size = tester.getSize(find.byType(RelayConnectionBanner));
      expect(size.width, 800);
      expect(size.height, greaterThanOrEqualTo(32));
      final strip = tester.widget<Container>(
        find
            .ancestor(
              of: find.text('Connecting…'),
              matching: find.byType(Container),
            )
            .first,
      );
      expect(
        strip.color,
        schemeOf(tester, find.byType(RelayConnectionBanner)).secondaryContainer,
      );
    });

    testWidgets('is a polite live region', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          banner(RelayConnectionPhase.offline, const Duration(seconds: 9)),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        tester.getSemantics(find.text('Offline')),
        isSemantics(label: 'Offline', isLiveRegion: true),
      );
      semantics.dispose();
    });

    testWidgets('slides down over short', (tester) async {
      await tester.pumpWidget(
        harness(
          banner(RelayConnectionPhase.connecting, const Duration(seconds: 1)),
        ),
      );
      await tester.pumpWidget(
        harness(
          banner(RelayConnectionPhase.connecting, const Duration(seconds: 2)),
        ),
      );
      await tester.pump(const Duration(milliseconds: 60));
      final midway = tester.getSize(find.byType(RelayConnectionBanner)).height;
      expect(midway, greaterThan(0));
      expect(midway, lessThan(32));
      await tester.pump(const Duration(milliseconds: 100));
      expect(
        tester.getSize(find.byType(RelayConnectionBanner)).height,
        greaterThanOrEqualTo(32),
      );
    });

    testWidgets('appears instantly under reduced motion (UID-012)', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          reduceMotion: true,
          banner(RelayConnectionPhase.connecting, const Duration(seconds: 1)),
        ),
      );
      await tester.pumpWidget(
        harness(
          reduceMotion: true,
          banner(RelayConnectionPhase.connecting, const Duration(seconds: 2)),
        ),
      );
      expect(tester.takeException(), isNull);
      expect(
        tester.getSize(find.byType(RelayConnectionBanner)).height,
        greaterThanOrEqualTo(32),
      );
      expect(tester.hasRunningAnimations, isFalse);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const RelayConnectionBanner(
            phase: RelayConnectionPhase.updating,
            notLiveFor: Duration(seconds: 3),
            connectingLabel: 'Connecting…',
            updatingLabel: 'Updating your chats from the server…',
            offlineLabel: 'Offline',
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayStatusIcon', () {
    const icons = {
      RelayMessageStatus.pending: Icons.schedule_rounded,
      RelayMessageStatus.sent: Icons.check_rounded,
      RelayMessageStatus.delivered: Icons.done_all_rounded,
      RelayMessageStatus.read: Icons.done_all_rounded,
      RelayMessageStatus.failed: Icons.error_rounded,
    };

    Widget icon(RelayMessageStatus status, {bool reduceMotion = false}) {
      return harness(
        reduceMotion: reduceMotion,
        Center(
          child: RelayStatusIcon(
            status: status,
            semanticsLabel: status.name,
            color: const Color(0xFF3A2E2A),
          ),
        ),
      );
    }

    double opacityOf(WidgetTester tester) => tester
        .widget<FadeTransition>(
          find.descendant(
            of: find.byType(RelayStatusIcon),
            matching: find.byType(FadeTransition),
          ),
        )
        .opacity
        .value;

    testWidgets('each status has its own glyph (UID-019)', (tester) async {
      for (final MapEntry(key: status, value: glyph) in icons.entries) {
        await tester.pumpWidget(icon(status));
        expect(find.byIcon(glyph), findsOneWidget, reason: status.name);
        expect(RelayStatusIcon.iconOf(status), glyph);
        expect(
          tester.getSize(find.byType(RelayStatusIcon)),
          const Size.square(16),
        );
      }
    });

    testWidgets('read is set apart by a filled circle, not color', (
      tester,
    ) async {
      const fill = ValueKey('relay-status-read-fill');
      await tester.pumpWidget(icon(RelayMessageStatus.delivered));
      expect(find.byKey(fill), findsNothing);

      await tester.pumpWidget(icon(RelayMessageStatus.read));
      final circle = tester.widget<Container>(find.byKey(fill));
      final decoration = circle.decoration! as BoxDecoration;
      expect(decoration.shape, BoxShape.circle);
      expect(decoration.color, const Color(0xFF3A2E2A));
      expect(tester.getSize(find.byKey(fill)), const Size.square(16));
      final tick = tester.widget<Icon>(find.byIcon(Icons.done_all_rounded));
      expect(tick.color, isNot(const Color(0xFF3A2E2A)));
    });

    testWidgets('screen readers hear the status label only', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(icon(RelayMessageStatus.sent));
      expect(find.bySemanticsLabel('sent'), findsOneWidget);
      await tester.pumpWidget(icon(RelayMessageStatus.delivered));
      expect(find.bySemanticsLabel('delivered'), findsOneWidget);
      await tester.pumpWidget(icon(RelayMessageStatus.read));
      expect(find.bySemanticsLabel('read'), findsOneWidget);
      semantics.dispose();
    });

    testWidgets('a status change cross-fades over short', (tester) async {
      await tester.pumpWidget(icon(RelayMessageStatus.sent));
      expect(opacityOf(tester), 1);
      await tester.pumpWidget(icon(RelayMessageStatus.delivered));
      await tester.pump(const Duration(milliseconds: 50));
      expect(opacityOf(tester), inExclusiveRange(0, 1));
      expect(find.byIcon(Icons.check_rounded), findsNothing);
      await tester.pump(const Duration(milliseconds: 100));
      expect(opacityOf(tester), 1);
    });

    testWidgets('changes instantly under reduced motion (UID-012)', (
      tester,
    ) async {
      await tester.pumpWidget(
        icon(RelayMessageStatus.sent, reduceMotion: true),
      );
      await tester.pumpWidget(
        icon(RelayMessageStatus.delivered, reduceMotion: true),
      );
      expect(opacityOf(tester), 1);
      expect(tester.hasRunningAnimations, isFalse);
    });
  });

  group('RelayBadge', () {
    Widget badge(int count, {TextScaler textScaler = TextScaler.noScaling}) {
      return harness(
        textScaler: textScaler,
        Center(
          child: RelayBadge(count: count, semanticsLabel: '$count unread'),
        ),
      );
    }

    testWidgets('hidden at zero', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(badge(0));
      expect(find.byType(Text), findsNothing);
      expect(tester.getSize(find.byType(RelayBadge)), Size.zero);
      expect(find.bySemanticsLabel('0 unread'), findsNothing);
      semantics.dispose();
    });

    testWidgets('shows the count, and 99+ above 99', (tester) async {
      for (final (count, text) in [
        (1, '1'),
        (12, '12'),
        (99, '99'),
        (100, '99+'),
        (4321, '99+'),
      ]) {
        await tester.pumpWidget(badge(count));
        expect(find.text(text), findsOneWidget, reason: '$count');
      }
    });

    testWidgets('a pill of at least 20×20 dp in unreadBadge colors', (
      tester,
    ) async {
      await tester.pumpWidget(badge(1));
      final size = tester.getSize(find.byType(RelayBadge));
      expect(size.height, 20);
      expect(size.width, greaterThanOrEqualTo(20));
      final semantic = RelaySemanticColors.of(
        tester.element(find.byType(RelayBadge)),
      );
      final decoration =
          tester
                  .widget<Container>(
                    find.descendant(
                      of: find.byType(RelayBadge),
                      matching: find.byType(Container),
                    ),
                  )
                  .decoration!
              as ShapeDecoration;
      expect(decoration.color, semantic.unreadBadge);
      expect(decoration.shape, isA<StadiumBorder>());
      expect(
        tester.widget<Text>(find.text('1')).style?.color,
        semantic.onUnreadBadge,
      );
    });

    testWidgets('reads its semantics label, not the digits', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(badge(120));
      expect(find.bySemanticsLabel('120 unread'), findsOneWidget);
      expect(find.bySemanticsLabel('99+'), findsNothing);
      semantics.dispose();
    });

    testWidgets('grows at 200% text without overflow (UID-011)', (
      tester,
    ) async {
      await tester.pumpWidget(badge(100, textScaler: doubleText));
      expect(tester.takeException(), isNull);
      expect(tester.getSize(find.byType(RelayBadge)).height, greaterThan(20));
    });
  });

  group('RelayLoadingView', () {
    double pulseOpacity(WidgetTester tester) => tester
        .widget<FadeTransition>(
          find.descendant(
            of: find.byType(RelayLoadingView),
            matching: find.byType(FadeTransition),
          ),
        )
        .opacity
        .value;

    testWidgets('the mark, a 24 dp spinner and the label', (tester) async {
      await tester.pumpWidget(
        harness(const RelayLoadingView(label: 'Loading your chats')),
      );
      expect(find.byType(RelayMark), findsOneWidget);
      expect(
        tester.getSize(find.byType(CircularProgressIndicator)),
        const Size.square(24),
      );
      expect(find.text('Loading your chats'), findsOneWidget);
      expect(
        tester.getCenter(find.byType(RelayMark)).dy,
        lessThan(tester.getCenter(find.byType(CircularProgressIndicator)).dy),
      );
    });

    testWidgets('compact is a 20 dp spinner and the label in a row', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(const RelayLoadingView(label: 'Loading', compact: true)),
      );
      expect(find.byType(RelayMark), findsNothing);
      final spinner = tester.getRect(find.byType(CircularProgressIndicator));
      expect(spinner.size, const Size.square(20));
      expect(
        spinner.right,
        lessThan(tester.getRect(find.text('Loading')).left),
      );
    });

    testWidgets('is a live region labelled with what loads', (tester) async {
      final semantics = tester.ensureSemantics();
      for (final compact in [false, true]) {
        await tester.pumpWidget(
          harness(RelayLoadingView(label: 'Loading devices', compact: compact)),
        );
        expect(
          tester.getSemantics(find.bySemanticsLabel('Loading devices')),
          isSemantics(label: 'Loading devices', isLiveRegion: true),
        );
      }
      semantics.dispose();
    });

    testWidgets('the mark pulses between 40% and full opacity', (tester) async {
      await tester.pumpWidget(
        harness(const RelayLoadingView(label: 'Loading')),
      );
      final seen = <double>[];
      for (var i = 0; i < 12; i++) {
        await tester.pump(const Duration(milliseconds: 150));
        seen.add(pulseOpacity(tester));
      }
      expect(seen.reduce((a, b) => a < b ? a : b), lessThan(0.6));
      expect(seen.reduce((a, b) => a > b ? a : b), greaterThan(0.9));
      expect(seen.every((o) => o >= 0.4 - 1e-9 && o <= 1), isTrue);
    });

    testWidgets('the mark is static under reduced motion (UID-012)', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(reduceMotion: true, const RelayLoadingView(label: 'Loading')),
      );
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 150));
        expect(pulseOpacity(tester), 1);
      }
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const Column(
            children: [
              RelayLoadingView(label: 'Loading your chats and devices'),
              RelayLoadingView(
                label: 'Checking your connection',
                compact: true,
              ),
            ],
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayEmptyView', () {
    Widget empty({Widget? action}) => RelayEmptyView(
      illustration: RelayIllustrationKind.emptyChats,
      title: 'No chats yet',
      message: 'Start one with the handle of someone you know.',
      action: action,
    );

    double artSize(WidgetTester tester) =>
        tester.getSize(find.byType(RelayIllustration)).width;

    testWidgets('a 160 dp illustration, the title and message', (tester) async {
      await tester.pumpWidget(harness(empty()));
      expect(artSize(tester), 160);
      expect(
        tester.widget<RelayIllustration>(find.byType(RelayIllustration)).kind,
        RelayIllustrationKind.emptyChats,
      );
      final title = tester.widget<Text>(find.text('No chats yet'));
      final theme = Theme.of(tester.element(find.byType(RelayEmptyView)));
      expect(title.style, theme.textTheme.headlineMedium);
      expect(title.textAlign, TextAlign.center);
      final message = tester.widget<Text>(
        find.text('Start one with the handle of someone you know.'),
      );
      expect(message.style?.color, theme.colorScheme.onSurfaceVariant);
    });

    testWidgets('96 dp above 1.5× text', (tester) async {
      await tester.pumpWidget(
        harness(empty(), textScaler: const TextScaler.linear(1.5)),
      );
      expect(artSize(tester), 160);
      await tester.pumpWidget(
        harness(empty(), textScaler: const TextScaler.linear(1.6)),
      );
      expect(artSize(tester), 96);
    });

    testWidgets('96 dp on screens shorter than 560 dp', (tester) async {
      usePhone(tester, size: const Size(360, 540));
      await tester.pumpWidget(harness(empty()));
      expect(artSize(tester), 96);
    });

    testWidgets('the action sits xl below the message', (tester) async {
      await tester.pumpWidget(
        harness(
          empty(
            action: const RelayButton(label: 'New chat', onPressed: noop),
          ),
        ),
      );
      final message = tester.getRect(
        find.text('Start one with the handle of someone you know.'),
      );
      final action = tester.getRect(find.byType(RelayButton));
      expect(action.top - message.bottom, 24);
    });

    testWidgets('the illustration is hidden from screen readers', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(harness(empty()));
      final node = tester.getSemantics(find.byType(RelayEmptyView));
      expect(
        node,
        isSemantics(
          label: 'No chats yet\nStart one with the handle of someone you know.',
        ),
      );
      semantics.dispose();
    });

    testWidgets('the G2 icon constructor still works', (tester) async {
      await tester.pumpWidget(
        harness(
          const RelayEmptyView.icon(
            icon: Icons.inbox_rounded,
            title: 'Nothing here',
          ),
        ),
      );
      expect(find.byIcon(Icons.inbox_rounded), findsOneWidget);
      expect(find.byType(RelayIllustration), findsNothing);
      expect(find.text('Nothing here'), findsOneWidget);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          empty(
            action: const RelayButton(label: 'Start a chat', onPressed: noop),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayErrorView', () {
    testWidgets('uses the offline illustration', (tester) async {
      await tester.pumpWidget(
        harness(const RelayErrorView(message: 'Cannot reach Relay.')),
      );
      expect(
        tester.widget<RelayIllustration>(find.byType(RelayIllustration)).kind,
        RelayIllustrationKind.offline,
      );
      expect(find.text('Cannot reach Relay.'), findsOneWidget);
    });

    testWidgets('a retry without a label uses the ARB "Retry"', (tester) async {
      var retried = 0;
      await tester.pumpWidget(
        harness(
          RelayErrorView(
            message: 'Check your connection.',
            onRetry: () => retried += 1,
          ),
        ),
      );
      expect(find.widgetWithText(RelayButton, 'Retry'), findsOneWidget);
      await tester.tap(find.text('Retry'));
      expect(retried, 1);
    });

    testWidgets('offers retry only with onRetry (UID-017)', (tester) async {
      await tester.pumpWidget(
        harness(
          const RelayErrorView(
            title: 'This link expired',
            message: 'Ask for a new code.',
            retryLabel: 'Retry',
          ),
        ),
      );
      expect(find.byType(RelayButton), findsNothing);
      expect(find.text('This link expired'), findsOneWidget);

      var retries = 0;
      await tester.pumpWidget(
        harness(
          RelayErrorView(
            message: 'Cannot reach Relay.',
            retryLabel: 'Retry',
            onRetry: () => retries += 1,
          ),
        ),
      );
      final retry = tester.widget<RelayButton>(find.byType(RelayButton));
      expect(retry.variant, RelayButtonVariant.tonal);
      await tester.tap(find.text('Retry'));
      expect(retries, 1);
    });

    testWidgets('is a live region', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(const RelayErrorView(message: 'Cannot reach Relay.')),
      );
      expect(
        tester.getSemantics(find.byType(RelayErrorView)),
        isSemantics(label: 'Cannot reach Relay.', isLiveRegion: true),
      );
      semantics.dispose();
    });

    testWidgets('fits at 200% text with a compact illustration (UID-011)', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const RelayErrorView(
            title: 'You are offline',
            message:
                'Cannot reach the server. Check your connection and try again.',
            retryLabel: 'Try again',
            onRetry: noop,
          ),
        ),
      );
      expect(tester.takeException(), isNull);
      expect(tester.getSize(find.byType(RelayIllustration)).width, 96);
    });
  });

  group('RelaySnackbar', () {
    Widget host({
      String? actionLabel,
      VoidCallback? onAction,
      bool screenReader = false,
    }) {
      return harness(
        screenReader: screenReader,
        Builder(
          builder: (context) => RelayButton(
            label: 'Show',
            onPressed: () => RelaySnackbar.show(
              context,
              message: 'Copied',
              actionLabel: actionLabel,
              onAction: onAction,
            ),
          ),
        ),
      );
    }

    testWidgets('lasts 4 s without an action', (tester) async {
      await tester.pumpWidget(host());
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      final bar = tester.widget<SnackBar>(find.byType(SnackBar));
      expect(bar.duration, const Duration(seconds: 4));
      expect(bar.action, isNull);
      await tester.pump(const Duration(seconds: 3));
      expect(find.text('Copied'), findsOneWidget);
      await tester.pump(const Duration(seconds: 1));
      await tester.pumpAndSettle();
      expect(find.text('Copied'), findsNothing);
    });

    testWidgets('lasts 8 s with an action, which it runs', (tester) async {
      var undone = 0;
      await tester.pumpWidget(
        host(actionLabel: 'Undo', onAction: () => undone += 1),
      );
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      expect(
        tester.widget<SnackBar>(find.byType(SnackBar)).duration,
        const Duration(seconds: 8),
      );
      await tester.pump(const Duration(seconds: 5));
      expect(find.text('Copied'), findsOneWidget);
      await tester.tap(find.text('Undo'));
      await tester.pumpAndSettle();
      expect(undone, 1);
    });

    testWidgets('with an action it goes away after 8 s', (tester) async {
      await tester.pumpWidget(host(actionLabel: 'Undo', onAction: noop));
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 7));
      await tester.pumpAndSettle();
      expect(find.text('Copied'), findsOneWidget);
      await tester.pump(const Duration(seconds: 1));
      await tester.pumpAndSettle();
      expect(find.text('Copied'), findsNothing);
    });

    testWidgets('with a screen reader only an action makes it wait', (
      tester,
    ) async {
      await tester.pumpWidget(
        host(actionLabel: 'Undo', onAction: noop, screenReader: true),
      );
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(minutes: 1));
      await tester.pumpAndSettle();
      expect(find.text('Copied'), findsOneWidget);
      await tester.tap(find.text('Undo'));
      await tester.pumpAndSettle();
      expect(find.text('Copied'), findsNothing);

      await tester.pumpWidget(host(screenReader: true));
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 4));
      await tester.pumpAndSettle();
      expect(find.text('Copied'), findsNothing);
    });

    testWidgets('floats with inverse colors and radius sm', (tester) async {
      await tester.pumpWidget(host());
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      final theme = Theme.of(tester.element(find.byType(SnackBar)));
      expect(theme.snackBarTheme.behavior, SnackBarBehavior.floating);
      final material = tester.widget<Material>(
        find
            .descendant(
              of: find.byType(SnackBar),
              matching: find.byType(Material),
            )
            .first,
      );
      expect(material.color, theme.colorScheme.inverseSurface);
      expect(
        material.shape,
        RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.sm),
        ),
      );
      expect(
        theme.snackBarTheme.actionTextColor,
        theme.colorScheme.inversePrimary,
      );
    });

    testWidgets('a new message replaces the current one', (tester) async {
      await tester.pumpWidget(host());
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsOneWidget);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Builder(
            builder: (context) => RelayButton(
              label: 'Show',
              onPressed: () => RelaySnackbar.show(
                context,
                message: 'Your message could not be sent right now',
                actionLabel: 'Retry',
                onAction: noop,
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Show'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });
}
