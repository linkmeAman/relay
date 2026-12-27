import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_choice.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/domain/chat_report.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/contact_fakes.dart';
import '../../../support/fakes.dart';

const _chat = '/conversations/c-1';
const _info = '$_chat/info';
const _reported = '$_chat/reported';
const _isBlocked = 'This person is blocked: ';
const _isNotBlocked = 'This person is not blocked: ';

final _row = find.text('Report this person');
final _reasons = find.text('Why do you report this person?');
final _question = find.text('Report and block this person?');
final _send = find.widgetWithText(RelayButton, 'Report and block');
final _again = find.widgetWithText(RelayButton, 'Try again');
final _sent = find.text('Report sent');

/// The real app with the one chat c-1, opened over the chat list.
class _App {
  _App({ContactState? contact = mayReport, bool deleted = false}) {
    chats.conversations = [
      conversation(contact: contact, peerDeleted: deleted),
    ];
  }

  final chats = FakeChatRepository();
  final contacts = FakeContactsRepository();
  late final GoRouter router;

  String get location => router.state.uri.toString();

  Future<void> open(WidgetTester tester, {String location = _chat}) async {
    final container = ProviderContainer.test(
      overrides: [
        authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
        sessionStoreProvider.overrideWithValue(
          FakeSessionStore()..session = sampleSession(),
        ),
        chatRepositoryProvider.overrideWithValue(chats),
        contactsRepositoryProvider.overrideWithValue(contacts),
      ],
    );
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    await tester.pumpAndSettle();
    router = container.read(appRouterProvider);
    unawaited(router.push<void>(location));
    await tester.pumpAndSettle();
    expect(this.location, location);
  }

  /// From Chat info to the explanation, with [reason] chosen.
  Future<void> explain(
    WidgetTester tester, [
    String reason = 'Insults or harassment',
  ]) async {
    await open(tester, location: _info);
    await _tap(tester, _row);
    await _tap(tester, find.text(reason));
    await _tap(tester, find.text('Continue'));
    expect(_question, findsOneWidget);
  }
}

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

/// A few frames, while a spinner turns that would never settle.
Future<void> _frames(WidgetTester tester) async {
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

Future<void> _openMenu(WidgetTester tester) =>
    _tap(tester, find.byTooltip('More chat options'));

void main() {
  group('the row', () {
    for (final (name, contact, deleted, shown, above) in [
      ('an older server: none', null, false, false, null),
      ('not allowed: none', mayBlock, false, false, 'Block'),
      ('allowed: below Block', mayReport, false, true, 'Block'),
      ('blocked: below Unblock', blockedMayReport, false, true, 'Unblock'),
      ('a deleted account: alone', mayReport, true, true, null),
      ('deleted, not allowed: none', mayBlock, true, false, null),
    ]) {
      testWidgets(name, (tester) async {
        final app = _App(contact: contact, deleted: deleted);
        await app.open(tester);
        void check() {
          expect(_row, shown ? findsOneWidget : findsNothing);
          if (above != null && shown) {
            expect(
              tester.getTopLeft(_row).dy,
              greaterThan(tester.getTopLeft(find.text(above).last).dy),
            );
          }
        }

        await _openMenu(tester);
        check();
        await _tap(tester, find.text('Chat info'));
        expect(app.location, _info);
        check();
      });
    }

    testWidgets('it follows the stored chat', (tester) async {
      final app = _App(contact: mayBlock);
      await app.open(tester, location: _info);
      expect(_row, findsNothing);
      app.chats.setContact(mayReport);
      await tester.pumpAndSettle();
      expect(_row, findsOneWidget);
    });

    testWidgets('two quick taps open the reasons once', (tester) async {
      final app = _App();
      await app.open(tester, location: _info);
      await tester.tap(_row);
      await tester.tap(_row, warnIfMissed: false);
      await tester.pumpAndSettle();
      expect(_reasons, findsOneWidget);
    });
  });

  testWidgets('from the menu: a reason, the explanation, then the report', (
    tester,
  ) async {
    final app = _App();
    await app.open(tester);
    await _openMenu(tester);
    await _tap(tester, _row);
    expect(_reasons, findsOneWidget);
    expect(find.text('Choose a reason. Nothing is sent yet.'), findsOneWidget);
    await _tap(tester, find.text('Threats'));
    await _tap(tester, find.text('Continue'));
    expect(find.text('Reason: Threats'), findsOneWidget);
    expect(
      find.text(
        'We get your reason and who is involved, not your messages. It also '
        "blocks this person: you can't write to each other. They are not told.",
      ),
      findsOneWidget,
    );
    expect(
      find.text('In danger? Call your local emergency number.'),
      findsOneWidget,
    );
    expect(find.byType(EditableText), findsOneWidget, reason: 'the chat below');
    expect(app.contacts.reports, isEmpty);

    await _tap(tester, _send);
    expect(app.contacts.reports, ['c-1 threat']);
    expect(app.location, _reported);
    expect(_sent, findsOneWidget);
  });

  for (final (label, reason) in [
    ('Spam or advertising', ChatReportReason.spam),
    ('Insults or harassment', ChatReportReason.harassment),
    ('Seems to be under 18', ChatReportReason.underage),
    ('Sexual content', ChatReportReason.sexual),
    ('Threats', ChatReportReason.threat),
    ('Something else', ChatReportReason.other),
  ]) {
    testWidgets('the reason "$label" is the one that is sent', (tester) async {
      final app = _App();
      await app.explain(tester, label);
      expect(find.text('Reason: $label'), findsOneWidget);
      await _tap(tester, _send);
      expect(app.contacts.reports, ['c-1 ${reason.name}']);
    });
  }

  group('nothing is sent', () {
    testWidgets('by closing the reasons', (tester) async {
      final app = _App();
      await app.open(tester, location: _info);
      for (final close in [
        () => tester.tap(find.text('Cancel')),
        () => tester.tapAt(const Offset(20, 20)),
        () => tester.binding.handlePopRoute(),
      ]) {
        await _tap(tester, _row);
        await _tap(tester, find.text('Threats'));
        await close();
        await tester.pumpAndSettle();
        expect(_reasons, findsNothing);
        expect(_question, findsNothing);
      }
      expect(app.contacts.reports, isEmpty);
      expect(app.location, _info);
    });

    testWidgets('by closing the explanation', (tester) async {
      final app = _App();
      await app.explain(tester);
      await _tap(tester, find.text('Cancel'));
      expect(_question, findsNothing);
      await _tap(tester, _row);
      await _tap(tester, find.text('Threats'));
      await _tap(tester, find.text('Continue'));
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(_question, findsNothing);
      expect(app.contacts.reports, isEmpty);
      expect(app.location, _info);
    });
  });

  group('while it is sent', () {
    testWidgets('the button is busy, takes no second tap, and nothing closes '
        'the question', (tester) async {
      final semantics = tester.ensureSemantics();
      final app = _App();
      final gate = app.contacts.reportGate = Completer<void>();
      await app.explain(tester);
      await tester.tap(_send);
      await tester.tap(_send, warnIfMissed: false);
      await _frames(tester);
      expect(
        tester.getSemantics(find.bySemanticsLabel('Report and block')),
        isSemantics(
          label: 'Report and block',
          value: 'In progress',
          isButton: true,
          hasEnabledState: true,
          isEnabled: false,
          hasTapAction: false,
          isLiveRegion: true,
        ),
      );
      await tester.tap(find.text('Cancel'), warnIfMissed: false);
      await _frames(tester);
      await tester.tapAt(const Offset(5, 5));
      await _frames(tester);
      await tester.fling(_question, const Offset(0, 600), 2000);
      await _frames(tester);
      await tester.binding.handlePopRoute();
      await _frames(tester);
      expect(_question, findsOneWidget);
      expect(_sent, findsNothing);
      expect(app.contacts.reports, hasLength(1));

      gate.complete();
      await tester.pumpAndSettle();
      expect(_sent, findsOneWidget);
      semantics.dispose();
    });

    testWidgets('a block that the chat shows is no answer', (tester) async {
      final app = _App();
      final gate = app.contacts.reportGate = Completer<void>();
      app.contacts.reportAnswer = const ChatReportNotConfirmed(
        ChatReportProblem.unclear,
      );
      await app.explain(tester);
      await tester.tap(_send);
      await _frames(tester);
      app.chats.setContact(blockedMayReport);
      await _frames(tester);
      expect(_question, findsOneWidget);
      expect(_sent, findsNothing);
      gate.complete();
      await tester.pumpAndSettle();
      expect(_question, findsOneWidget);
      expect(_sent, findsNothing);
      expect(_again, findsOneWidget);
    });

    for (final (answer, text) in [
      (const ChatReportSent(blocked: true), 'Report sent'),
      (
        const ChatReportNotConfirmed(ChatReportProblem.refused),
        'Your report was not sent. Try again.',
      ),
    ]) {
      testWidgets('a chat that goes meanwhile still tells the end: $text', (
        tester,
      ) async {
        final app = _App();
        final gate = app.contacts.reportGate = Completer<void>();
        app.contacts.reportAnswer = answer;
        await app.explain(tester);
        await tester.tap(_send);
        await _frames(tester);
        app.router.goNamed(AppRoutes.chatsName);
        await _frames(tester);
        expect(_question, findsNothing);
        gate.complete();
        await _frames(tester);
        expect(
          find.descendant(of: find.byType(SnackBar), matching: find.text(text)),
          findsOneWidget,
        );
        expect(app.location, AppRoutes.chats);
      });
    }
  });

  group('the answer', () {
    testWidgets('blocked: it says so and how to unblock; the chat shows it', (
      tester,
    ) async {
      final app = _App();
      await app.open(tester);
      await _openMenu(tester);
      await _tap(tester, _row);
      await _tap(tester, find.text('Threats'));
      await _tap(tester, find.text('Continue'));
      // As the engine: the stored chat changes with the answer.
      app.contacts.onReport = () => app.chats.setContact(blockedMayReport);
      await _tap(tester, _send);
      expect(_sent, findsOneWidget);
      expect(find.textContaining(_isBlocked), findsOneWidget);
      expect(
        find.text('To unblock, open You > Settings > Blocked people.'),
        findsOneWidget,
      );
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(app.location, _chat);
      expect(find.text('You blocked @alice'), findsOneWidget);
    });

    testWidgets('not blocked: it says why, and nothing about unblocking', (
      tester,
    ) async {
      final app = _App(deleted: true);
      app.contacts.reportAnswer = const ChatReportSent(blocked: false);
      await app.explain(tester);
      await _tap(tester, _send);
      expect(_sent, findsOneWidget);
      expect(find.textContaining(_isNotBlocked), findsOneWidget);
      expect(find.textContaining(_isBlocked), findsNothing);
      expect(find.textContaining('unblock'), findsNothing);
      await _tap(tester, find.text('Back to Chats'));
      expect(app.location, AppRoutes.chats);
    });

    testWidgets('a person who was blocked before is reported all the same', (
      tester,
    ) async {
      final app = _App(contact: blockedMayReport);
      await app.explain(tester);
      await _tap(tester, _send);
      expect(app.contacts.reports, hasLength(1));
      expect(_sent, findsOneWidget);
    });
  });

  group('a failure keeps the reason and offers to try again:', () {
    for (final (problem, text) in [
      (
        ChatReportProblem.unclear,
        "We don't know if your report arrived. Check your connection and try "
            'again.',
      ),
      (
        ChatReportProblem.tooMany,
        'You sent many reports in a short time. This one was not sent. Try '
            'again later.',
      ),
      (
        ChatReportProblem.sessionEnded,
        'Your session has ended. Sign in again.',
      ),
      (ChatReportProblem.refused, 'Your report was not sent. Try again.'),
    ]) {
      testWidgets(problem.name, (tester) async {
        final semantics = tester.ensureSemantics();
        final app = _App();
        app.contacts.reportAnswer = ChatReportNotConfirmed(problem);
        await app.explain(tester);
        await _tap(tester, _send);
        expect(find.text(text), findsOneWidget);
        expect(
          tester.getSemantics(find.text(text)),
          isSemantics(label: text, isLiveRegion: true),
        );
        expect(find.text('Reason: Insults or harassment'), findsOneWidget);
        expect(_sent, findsNothing);
        expect(app.location, _info);

        app.contacts.reportAnswer = const ChatReportSent(blocked: true);
        final gate = app.contacts.reportGate = Completer<void>();
        await tester.tap(_again);
        await _frames(tester);
        expect(find.text(text), findsNothing);
        gate.complete();
        await tester.pumpAndSettle();
        expect(app.contacts.reports, ['c-1 harassment', 'c-1 harassment']);
        expect(_sent, findsOneWidget);
        semantics.dispose();
      });
    }

    testWidgets('but not for a chat the server no longer knows', (
      tester,
    ) async {
      final app = _App();
      app.contacts.reportFailure = const RelayFailure(RelayErrorCode.notFound);
      await app.explain(tester);
      await _tap(tester, _send);
      expect(
        find.text(
          'The server no longer knows this chat. Your report was not sent.',
        ),
        findsOneWidget,
      );
      expect(_again, findsNothing);
      expect(_send, findsNothing);
      await _tap(tester, find.text('Close'));
      expect(_question, findsNothing);
      expect(app.contacts.reports, hasLength(1));
      expect(find.byType(ChatInfoScreen), findsOneWidget);
    });
  });

  testWidgets('the page "Report sent" can not be opened by a link', (
    tester,
  ) async {
    final app = _App(contact: blockedMayReport);
    await app.open(tester);
    app.router.go(_reported);
    await tester.pumpAndSettle();
    expect(app.location, _chat);
    expect(find.byType(ConversationScreen), findsOneWidget);
    expect(_sent, findsNothing);
  });

  group('small phones and large text', () {
    for (final (size, scale) in [
      (const Size(320, 640), 2.0),
      (const Size(320, 480), 2.0),
      (const Size(360, 640), 1.0),
      (const Size(392, 800), 1.0),
      (const Size(690, 360), 1.3),
    ]) {
      testWidgets('every step at ${size.width.round()}x${size.height.round()}, '
          'text $scale, can be read and tapped', (tester) async {
        final semantics = tester.ensureSemantics();
        tester.view
          ..physicalSize = size
          ..devicePixelRatio = 1;
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearAllTestValues);
        Future<void> check() async {
          expect(tester.takeException(), isNull);
          await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
          // Not by the guideline: it measures only the part of a row that is
          // not scrolled away.
          for (final type in [RelayButton, RelayChoiceRow, RelaySettingsRow]) {
            for (final target in find.byType(type).evaluate()) {
              expect(target.size!.height, greaterThanOrEqualTo(48));
              expect(target.size!.width, greaterThanOrEqualTo(48));
            }
          }
        }

        final app = _App();
        app.contacts.reportAnswer = const ChatReportNotConfirmed(
          ChatReportProblem.unclear,
        );
        await app.open(tester);
        await _openMenu(tester);
        await check();
        await _tap(tester, _row);
        await check();
        await _tap(tester, find.text('Seems to be under 18'));
        await check();
        await _tap(tester, find.text('Continue'));
        await check();
        await _tap(tester, _send);
        await check();
        // What went wrong is in view without looking for it.
        expect(
          find.textContaining("We don't know if").hitTestable(),
          findsOneWidget,
        );
        app.contacts.reportAnswer = const ChatReportSent(blocked: true);
        await _tap(tester, _again);
        await check();
        expect(
          tester.getSemantics(_sent),
          isSemantics(label: 'Report sent', isHeader: true),
        );
        await _tap(tester, find.text('Back to Chats'));
        expect(app.location, AppRoutes.chats);
        semantics.dispose();
      });
    }
  });

  testWidgets('the row and the reasons say what they are', (tester) async {
    final semantics = tester.ensureSemantics();
    final app = _App();
    await app.open(tester, location: _info);
    expect(
      tester.getSemantics(_row),
      isSemantics(
        label:
            'Report this person\nTell us what is wrong. It also blocks this '
            'person.',
        isButton: true,
        hasTapAction: true,
      ),
    );
    await _tap(tester, _row);
    expect(
      tester.getSemantics(_reasons),
      isSemantics(label: 'Why do you report this person?', isHeader: true),
    );
    await _tap(tester, find.text('Threats'));
    expect(
      tester.getSemantics(find.bySemanticsLabel('Threats')),
      isSemantics(
        label: 'Threats',
        isChecked: true,
        isInMutuallyExclusiveGroup: true,
        hasTapAction: true,
      ),
    );
    semantics.dispose();
  });
}
