import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/core/ui/tokens/relay_layout.dart';
import 'package:relay/core/ui/tokens/relay_size.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/chat_fakes.dart';
import '../../../support/chat_info_fakes.dart';
import '../../../support/pump.dart';

Future<void> _pump(
  WidgetTester tester,
  FakeChatRepository repository, {
  TextScaler textScaler = TextScaler.noScaling,
  TextDirection textDirection = TextDirection.ltr,
  bool settle = true,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      Directionality(
        textDirection: textDirection,
        child: const ChatInfoScreen(conversationId: 'c-1'),
      ),
      overrides: [chatRepositoryProvider.overrideWithValue(repository)],
      textScaler: textScaler,
    ),
  );
  settle ? await tester.pumpAndSettle() : await tester.pump();
}

/// Every text on screen, top to bottom.
List<String> _texts(WidgetTester tester) {
  double top(Element text) => tester.getTopLeft(find.byWidget(text.widget)).dy;
  final texts = find.byType(Text).evaluate().toList()
    ..sort((a, b) => top(a).compareTo(top(b)));
  return [for (final text in texts) (text.widget as Text).data ?? ''];
}

FakeChatRepository _named(String handle) =>
    FakeChatRepository()..conversations = [conversation(peerHandle: handle)];

final Finder _copy = find.text('Copy username');

void main() {
  group('states (UID-017)', () {
    testWidgets('CI-58, CI-59, CI-65 it shows who it is and Copy username, '
        'and nothing else', (tester) async {
      await _pump(tester, FakeChatRepository());

      expect(_texts(tester), ['Chat info', 'AL', '@alice', 'Copy username']);
      expect(
        tester.widget<RelayAvatar>(find.byType(RelayAvatar)).size,
        RelayAvatarSize.hero,
      );
      final avatar = tester.getRect(find.byType(RelayAvatar));
      final name = tester.getRect(find.text('@alice'));
      final copy = tester.getRect(find.byType(RelaySettingsRow));
      expect(avatar.top - tester.getRect(find.byType(AppBar)).bottom, 24);
      expect(name.top - avatar.bottom, 16);
      expect(copy.top - name.bottom, 24);
      expect(name.center.dx, avatar.center.dx);
      expect(copy.width, RelayLayout.listWidth);
      final theme = Theme.of(tester.element(find.text('@alice')));
      expect(
        tester
            .renderObject<RenderParagraph>(find.text('@alice'))
            .text
            .style
            ?.fontSize,
        theme.textTheme.titleLarge!.fontSize,
      );
    });

    testWidgets('CI-62 loading: no name and no copy', (tester) async {
      final repository = SummaryChatRepository()
        ..summaryGate = Completer<void>();
      await _pump(tester, repository, settle: false);

      expect(find.text('Chat info'), findsOneWidget);
      expect(find.text('Loading chat info…'), findsOneWidget);
      expect(find.byType(RelayAvatar), findsNothing);
      expect(_copy, findsNothing);

      repository.summaryGate!.complete();
      await tester.pumpAndSettle();
      expect(find.text('@alice'), findsOneWidget);
      expect(find.text('Loading chat info…'), findsNothing);
    });

    testWidgets('CI-62 a failed read says so at once, and Retry reads again', (
      tester,
    ) async {
      final repository = SummaryChatRepository()
        ..summaryFailure = const RelayFailure(RelayErrorCode.storage);
      await _pump(tester, repository, settle: false);
      await tester.pump(const Duration(milliseconds: 100));

      expect(find.text("Couldn't load chat info."), findsOneWidget);
      expect(find.text('Chat unavailable.'), findsNothing);
      expect(_copy, findsNothing);

      repository
        ..summaryFailure = null
        ..summaryGate = Completer<void>();
      await tester.tap(find.text('Retry'));
      await tester.pump();
      expect(find.text('Loading chat info…'), findsOneWidget);
      expect(find.text('Retry'), findsNothing);
      repository.summaryGate!.complete();
      await tester.pumpAndSettle();
      expect(find.text('@alice'), findsOneWidget);
    });

    testWidgets('CI-62 no Retry where it can not help', (tester) async {
      final repository = SummaryChatRepository()
        ..summaryFailure = const RelayFailure(RelayErrorCode.invalidInput);
      await _pump(tester, repository, settle: false);
      // Riverpod tries other failures again by itself for a while.
      expect(find.text('Loading chat info…'), findsOneWidget);
      await tester.pump(const Duration(seconds: 1));
      expect(find.text('Loading chat info…'), findsOneWidget);
      await tester.pumpAndSettle(const Duration(seconds: 1));
      for (var i = 0; i < 60; i += 1) {
        await tester.pump(const Duration(seconds: 1));
      }

      expect(find.text("Couldn't load chat info."), findsOneWidget);
      expect(find.text('Retry'), findsNothing);
    });

    testWidgets('CI-106 a chat this phone does not hold', (tester) async {
      await _pump(tester, FakeChatRepository()..conversations = const []);

      expect(_texts(tester), [
        'Chat info',
        'Chat unavailable.',
        "This chat isn't available on this device.",
      ]);
      expect(find.byType(RelayAvatar), findsNothing);
    });

    testWidgets('CI-63, CI-104 offline: the name, no error and no strip', (
      tester,
    ) async {
      await _pump(
        tester,
        FakeChatRepository()..phase = ConnectionPhase.offline,
      );
      await tester.pump(const Duration(seconds: 3));

      expect(_texts(tester), ['Chat info', 'AL', '@alice', 'Copy username']);
    });

    testWidgets('CI-64 it asks for no messages and no lookup', (tester) async {
      final repository = FakeChatRepository();
      await _pump(tester, repository);

      expect(find.text('@alice'), findsOneWidget);
      expect(repository.watchMessagesCalls, 0);
      expect(repository.loadOlderCalls, 0);
      expect(repository.lookups, isEmpty);
      expect(repository.markedRead, isEmpty);
    });

    testWidgets('CI-107 the name stays while the chats are written again', (
      tester,
    ) async {
      final repository = FakeChatRepository();
      await _pump(tester, repository);
      repository
        ..conversations = const []
        ..setMessages('c-1', const []);
      await tester.pumpAndSettle();
      expect(find.text('@alice'), findsOneWidget);
      expect(find.text('Chat unavailable.'), findsNothing);
    });
  });

  group('Copy username', () {
    testWidgets('CI-60, CI-127 it copies the bare username and says so aloud', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final copied = captureClipboard(tester);
      await _pump(tester, FakeChatRepository());
      await tester.tap(_copy);
      await tester.pumpAndSettle();

      expect(copied, ['alice']);
      expect(find.text('Username copied.'), findsOneWidget);
      SemanticsNode? notice = tester.getSemantics(
        find.text('Username copied.'),
      );
      expect(notice.label, 'Username copied.');
      while (notice != null && !notice.flagsCollection.isLiveRegion) {
        notice = notice.parent;
      }
      expect(notice, isNotNull, reason: 'a live region holds the text');
      semantics.dispose();
    });

    testWidgets('CI-50 it never claims a copy that failed', (tester) async {
      final gate = Completer<void>();
      final copied = captureClipboard(tester, refuse: true, gate: gate);
      await _pump(tester, FakeChatRepository());
      await tester.tap(_copy);
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsNothing);

      gate.complete();
      await tester.pumpAndSettle();
      expect(copied, isEmpty);
      expect(find.text("Couldn't copy username."), findsOneWidget);
      expect(find.text('Username copied.'), findsNothing);
    });

    testWidgets('CI-102 a copy or a read that ends after the page is gone', (
      tester,
    ) async {
      final gate = Completer<void>();
      captureClipboard(tester, gate: gate);
      final repository = SummaryChatRepository();
      Future<void> leave() => tester.pumpWidget(
        relayTestApp(
          const Scaffold(),
          overrides: [chatRepositoryProvider.overrideWithValue(repository)],
        ),
      );
      await _pump(tester, repository);
      await tester.tap(_copy);
      await tester.pump();
      await leave();
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsNothing);

      repository.summaryGate = Completer<void>();
      await _pump(tester, repository, settle: false);
      await leave();
      repository.summaryGate!.complete();
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });

  group('for everyone', () {
    setUpAll(loadGoldenFonts);

    testWidgets('CI-117 it is read as title, name as a heading, copy', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await _pump(tester, FakeChatRepository());

      final nodes = [
        for (final node in tester.semantics.simulatedAccessibilityTraversal())
          if (node.label.isNotEmpty) node,
      ];
      expect(
        [for (final node in nodes) node.label],
        ['Chat info', '@alice', 'Copy username'],
      );
      expect(nodes[1], isSemantics(isHeader: true, isButton: false));
      expect(nodes[2], isSemantics(isButton: true, hasTapAction: true));
      semantics.dispose();
    });

    for (final (name, scale) in [
      ('normal text', TextScaler.noScaling),
      ('200% text', doubleTextScaler),
    ]) {
      testWidgets('CI-119, CI-120 360x640, $name: the longest username is '
          'whole and Copy can be reached', (tester) async {
        tester.view
          ..physicalSize = const Size(360, 640)
          ..devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final copied = captureClipboard(tester);
        await _pump(tester, _named(widestHandle), textScaler: scale);
        expect(tester.takeException(), isNull);

        final text = find.text('@$widestHandle');
        final paragraph = tester.renderObject<RenderParagraph>(text);
        expect(paragraph.didExceedMaxLines, isFalse);
        final rect = tester.getRect(text);
        expect(rect.left, greaterThanOrEqualTo(16));
        expect(rect.right, lessThanOrEqualTo(344));
        final boxes = paragraph.getBoxesForSelection(
          TextSelection(baseOffset: 0, extentOffset: widestHandle.length + 1),
        );
        expect(boxes.length, greaterThan(1), reason: 'it wraps');
        for (final box in boxes) {
          expect(box.right, lessThanOrEqualTo(rect.width + 0.01));
          expect(box.bottom, lessThanOrEqualTo(rect.height + 0.01));
        }

        await tester.ensureVisible(_copy);
        await tester.pumpAndSettle();
        await tester.tap(_copy);
        await tester.pumpAndSettle();
        expect(copied, [widestHandle]);
      });
    }

    testWidgets('CI-121 right to left: rows mirror, the name still starts '
        'with @', (tester) async {
      await _pump(
        tester,
        FakeChatRepository(),
        textDirection: TextDirection.rtl,
      );

      expect(
        tester.getCenter(find.byIcon(Icons.content_copy_rounded)).dx,
        greaterThan(tester.getCenter(_copy).dx),
      );
      final paragraph = tester.renderObject<RenderParagraph>(
        find.text('@alice'),
      );
      double left(int offset) => paragraph
          .getBoxesForSelection(
            TextSelection(baseOffset: offset, extentOffset: offset + 1),
          )
          .single
          .left;
      expect(left(0), lessThan(left(1)));
    });

    testWidgets('CI-122 the page moves nothing by itself', (tester) async {
      await _pump(tester, FakeChatRepository());
      expect(tester.binding.hasScheduledFrame, isFalse);
    });
  });
}
