import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_connection_banner.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/application/contact_action_controller.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/chat_fakes.dart';
import '../../../support/contact_fakes.dart';
import '../../../support/pump.dart';

const _path = '/conversations/c-1';
const _unconfirmed = "Couldn't confirm. Check your connection and try again.";
const _notFound = RelayFailure(RelayErrorCode.notFound);
const _notSaved =
    'Not saved on this phone yet. If Relay closes now, this text is lost.';

final _box = find.widgetWithText(TextField, 'Message');
final _row = find.text('You blocked @alice');
final _block = find.text('Block');
final _unblock = find.text('Unblock');
final _pending = find.text('Waiting for confirmation');
final _question = find.text('Block @alice?');
final _offline = find.byType(RelayConnectionBanner);

/// Chat, chat info and a page below them, with routes like the app's.
class _App {
  _App({ContactState? contact = mayBlock}) {
    chats.conversations = [conversation(contact: contact)];
  }

  final chats = FakeChatRepository();
  final contacts = FakeContactsRepository();
  late final GoRouter router;

  Future<void> pump(
    WidgetTester tester, {
    String location = _path,
    TextScaler textScaler = TextScaler.noScaling,
  }) async {
    router = GoRouter(
      initialLocation: location,
      routes: [
        GoRoute(
          path: AppRoutes.chats,
          name: AppRoutes.chatsName,
          builder: (_, _) => const Scaffold(body: Text('chats route')),
        ),
        GoRoute(
          path: AppRoutes.conversation,
          name: AppRoutes.conversationName,
          builder: (_, _) => const ConversationScreen(conversationId: 'c-1'),
          routes: [
            GoRoute(
              path: AppRoutes.chatInfoSegment,
              name: AppRoutes.chatInfoName,
              builder: (_, _) => const ChatInfoScreen(conversationId: 'c-1'),
            ),
          ],
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          chatRepositoryProvider.overrideWithValue(chats),
          contactsRepositoryProvider.overrideWithValue(contacts),
        ],
        child: MaterialApp.router(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          routerConfig: router,
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context).copyWith(textScaler: textScaler),
            child: child!,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  /// The phone has stored a new summary.
  Future<void> show(WidgetTester tester, ContactState contact) async {
    chats.setContact(contact);
    await tester.pumpAndSettle();
  }
}

/// A few frames, while a spinner turns that would never settle.
Future<void> _frames(WidgetTester tester) async {
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

Future<void> _openMenu(WidgetTester tester) async {
  await tester.tap(find.byTooltip('More chat options'));
  await _frames(tester);
}

/// Block in the menu, and yes to the question.
Future<void> _blockFromMenu(WidgetTester tester) async {
  await _openMenu(tester);
  await tester.tap(_block);
  await tester.pumpAndSettle();
  await tester.tap(_block);
  await _frames(tester);
}

void _smallPhone(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(360, 640)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

void main() {
  testWidgets(
    'deleted_chat_open_and_info keeps a saving draft and disables send',
    (tester) async {
      final app = _App();
      await app.pump(tester);
      await tester.enterText(_box, 'keep this draft');
      final gate = app.chats.draftGate = Completer<void>();
      app.chats.setConversations([
        conversation(peerDeleted: true, contact: blocked),
      ]);
      await _frames(tester);
      expect(_box, findsOneWidget);
      expect(find.text("You can't message this user."), findsOneWidget);
      final button = tester.widget<IconButton>(
        find.ancestor(
          of: find.byTooltip('Send'),
          matching: find.byType(IconButton),
        ),
      );
      expect(button.onPressed, isNull);
      expect(app.chats.sentTexts, isEmpty);
      gate.complete();
      await tester.pumpAndSettle();
      expect(app.chats.drafts['c-1'], 'keep this draft');
      expect(_box, findsNothing);
      expect(find.text("You can't message this user."), findsOneWidget);
      expect(_row, findsNothing);
      expect(_unblock, findsNothing);
    },
  );

  testWidgets('confirming after deletion does not block', (tester) async {
    final app = _App();
    await app.pump(tester);
    await _openMenu(tester);
    await tester.tap(_block);
    await tester.pumpAndSettle();
    expect(_question, findsOneWidget);
    app.chats.setConversations([
      conversation(peerDeleted: true, contact: mayBlock),
    ]);
    await tester.pumpAndSettle();
    expect(_question, findsOneWidget);
    await tester.tap(_block.last);
    await tester.pumpAndSettle();
    expect(_question, findsNothing);
    expect(app.contacts.changes, isEmpty);
  });

  testWidgets('deletion ends a pending block without an error', (tester) async {
    final app = _App();
    final gate = app.contacts.changeGate = Completer<void>();
    app.contacts.changeFailure = _notFound;
    await app.pump(tester);
    await _blockFromMenu(tester);
    final providers = ProviderScope.containerOf(tester.element(_box));
    expect(providers.read(contactActionProvider('c-1')), isTrue);
    app.chats.setConversations([
      conversation(peerDeleted: true, contact: mayBlock),
    ]);
    await _frames(tester);
    expect(_pending, findsNothing);
    gate.complete();
    await tester.pumpAndSettle();
    expect(providers.read(contactActionProvider('c-1')), isFalse);
    expect(_pending, findsNothing);
    expect(find.text(_unconfirmed), findsNothing);
    expect(find.textContaining("Couldn't block"), findsNothing);
  });

  group('the control in the menu and in chat info', () {
    for (final (name, contact, control) in <(String, ContactState?, Finder?)>[
      ('an older server: none', null, null),
      (
        'blocking switched off: none',
        const ContactState(
          blockedByMe: false,
          endedByMe: false,
          canBlock: false,
        ),
        null,
      ),
      ('allowed: Block', mayBlock, _block),
      ('blocked: Unblock', blocked, _unblock),
      (
        'blocked, but blocking switched off: Unblock',
        const ContactState(
          blockedByMe: true,
          endedByMe: false,
          canBlock: false,
        ),
        _unblock,
      ),
    ]) {
      testWidgets(name, (tester) async {
        final app = _App(contact: contact);
        await app.pump(tester);
        final inBar = _unblock.evaluate().length;
        expect(inBar, contact?.blockedByMe ?? false ? 1 : 0);
        await _openMenu(tester);
        for (final text in [_block, _unblock]) {
          expect(
            text,
            findsNWidgets(
              (text == control ? 1 : 0) + (text == _unblock ? inBar : 0),
            ),
          );
        }

        app.router.go('$_path/info');
        await tester.pumpAndSettle();
        for (final text in [_block, _unblock]) {
          expect(text, text == control ? findsOneWidget : findsNothing);
        }
      });
    }
  });

  group('blocking', () {
    testWidgets('it asks first, and Cancel asks the server nothing', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await _openMenu(tester);
      await tester.tap(_block);
      await tester.pumpAndSettle();
      expect(_question, findsOneWidget);
      expect(
        find.text(
          "You and @alice can't message each other. The chat stays. "
          'They are not told.\n\n'
          'They stop seeing new delivered and read marks from you.',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(app.contacts.changes, isEmpty);
      expect(_box, findsOneWidget);
    });

    testWidgets('nothing changes before the summary shows it', (tester) async {
      final app = _App();
      final gate = app.contacts.changeGate = Completer<void>();
      await app.pump(tester);
      await _blockFromMenu(tester);
      expect(app.contacts.changes, ['block u-alice c-1']);
      expect(_box, findsOneWidget);
      expect(_pending, findsOneWidget);
      expect(_row, findsNothing);

      gate.complete();
      await _frames(tester);
      expect(_box, findsOneWidget);
      expect(_pending, findsOneWidget);

      await app.show(tester, blocked);
      expect(_box, findsNothing);
      expect(_pending, findsNothing);
      expect(_row, findsOneWidget);
      expect(_unblock, findsOneWidget);
    });

    testWidgets('while it runs the menu says so and takes no second press', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final app = _App();
      app.contacts.changeGate = Completer<void>();
      await app.pump(tester);
      await _blockFromMenu(tester);
      await _openMenu(tester);
      expect(
        tester.getSemantics(find.bySemanticsLabel('Block')),
        isSemantics(
          label: 'Block',
          value: 'In progress',
          isButton: true,
          hasEnabledState: true,
          isEnabled: false,
          hasTapAction: false,
        ),
      );
      await tester.tap(_block, warnIfMissed: false);
      await _frames(tester);
      expect(_question, findsNothing);
      expect(app.contacts.changes, hasLength(1));
      semantics.dispose();
    });

    testWidgets('two quick presses on the answer ask the server once', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester, location: AppRoutes.chats);
      unawaited(app.router.push<void>(_path));
      await tester.pumpAndSettle();
      await _openMenu(tester);
      await tester.tap(_block);
      await tester.pumpAndSettle();
      await tester.tap(_block);
      await tester.tap(_block, warnIfMissed: false);
      await _frames(tester);
      expect(app.contacts.changes, hasLength(1));
      expect(find.byType(ConversationScreen), findsOneWidget);
    });

    testWidgets('a lost answer ends after 10 seconds with a message, and Block '
        'is there again', (tester) async {
      final app = _App();
      app.contacts.changeFailure = const RelayFailure(RelayErrorCode.network);
      await app.pump(tester);
      await _blockFromMenu(tester);
      await tester.pump(const Duration(seconds: 9));
      expect(_pending, findsOneWidget);
      expect(find.text(_unconfirmed), findsNothing);
      await tester.pump(const Duration(seconds: 1));
      await tester.pump();
      expect(find.text(_unconfirmed), findsOneWidget);
      expect(_box, findsOneWidget);
      expect(_pending, findsNothing);

      app.contacts.changeFailure = null;
      await tester.pumpAndSettle(const Duration(seconds: 5));
      await _blockFromMenu(tester);
      await app.show(tester, blocked);
      expect(app.contacts.changes, hasLength(2));
      expect(_row, findsOneWidget);
    });

    testWidgets('a confirmed block that another device takes back ends after '
        '10 seconds without a message', (tester) async {
      final app = _App();
      await app.pump(tester);
      await _blockFromMenu(tester);
      expect(_pending, findsOneWidget);
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      expect(_pending, findsNothing);
      expect(find.byType(SnackBar), findsNothing);
      expect(_box, findsOneWidget);
      await _openMenu(tester);
      await tester.tap(_block);
      await tester.pumpAndSettle();
      expect(_question, findsOneWidget);
    });

    for (final (code, text) in [
      (RelayErrorCode.notFound, "Couldn't block @alice. Try again."),
      (RelayErrorCode.invalidInput, "Couldn't block @alice. Try again."),
      (
        RelayErrorCode.rateLimited,
        'Too many attempts. Wait a moment and try again.',
      ),
      (RelayErrorCode.notSignedIn, 'Your session has ended. Sign in again.'),
    ]) {
      testWidgets('a refusal ends it at once: ${code.name}', (tester) async {
        final app = _App();
        app.contacts.changeFailure = RelayFailure(code);
        await app.pump(tester);
        await _blockFromMenu(tester);
        expect(find.text(text), findsOneWidget);
        expect(_pending, findsNothing);
        expect(_box, findsOneWidget);
      });
    }

    testWidgets('from chat info; an error still shows after leaving it', (
      tester,
    ) async {
      final app = _App();
      final gate = app.contacts.changeGate = Completer<void>();
      app.contacts.changeFailure = _notFound;
      await app.pump(tester, location: '$_path/info');
      await tester.tap(_block);
      await tester.pumpAndSettle();
      await tester.tap(_block.last);
      await _frames(tester);
      expect(app.contacts.changes, ['block u-alice c-1']);

      app.router.pop();
      await _frames(tester);
      await _frames(tester);
      await _frames(tester);
      expect(find.byType(ChatInfoScreen), findsNothing);
      expect(_pending, findsOneWidget);
      gate.complete();
      await _frames(tester);
      expect(find.text("Couldn't block @alice. Try again."), findsOneWidget);
      expect(_pending, findsNothing);
      expect(_box, findsOneWidget);
    });

    testWidgets('leaving the chat while it runs; it is still under way after', (
      tester,
    ) async {
      final app = _App();
      final gate = app.contacts.changeGate = Completer<void>();
      await app.pump(tester);
      await _blockFromMenu(tester);
      app.router.go(AppRoutes.chats);
      await tester.pumpAndSettle();
      expect(find.text('chats route'), findsOneWidget);
      app.router.go(_path);
      await _frames(tester);
      await _frames(tester);
      expect(_pending, findsOneWidget);

      gate.complete();
      await _frames(tester);
      await app.show(tester, blocked);
      expect(_row, findsOneWidget);
      expect(app.contacts.changes, hasLength(1));
      expect(tester.takeException(), isNull);
    });
  });

  group('the message box and the row (ADR-061, ADR-063)', () {
    testWidgets('it saves the text first and only then gives way', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      await tester.enterText(_box, 'half a thought');
      final gate = app.chats.draftGate = Completer<void>();
      app.chats.setContact(blocked);
      await _frames(tester);
      expect(app.chats.draftCalls, ['open', 'save half a thought']);
      expect(_box, findsOneWidget);
      expect(_row, findsNothing);

      gate.complete();
      await tester.pumpAndSettle();
      expect(app.chats.drafts['c-1'], 'half a thought');
      expect(_box, findsNothing);
      expect(_row, findsOneWidget);
    });

    testWidgets('text typed during that save is saved as well', (tester) async {
      final app = _App();
      await app.pump(tester);
      await tester.enterText(_box, 'one');
      final gate = app.chats.draftGate = Completer<void>();
      app.chats.setContact(blocked);
      await _frames(tester);
      await tester.enterText(_box, 'one two');
      gate.complete();
      await tester.pump();
      expect(_box, findsOneWidget);
      await tester.pumpAndSettle(const Duration(seconds: 1));
      expect(app.chats.drafts['c-1'], 'one two');
      expect(_row, findsOneWidget);
    });

    testWidgets('if saving fails the box stays with its text and says so', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      app.chats.failures['saveDraft'] = const RelayFailure(
        RelayErrorCode.storage,
      );
      await tester.enterText(_box, 'keep me');
      await app.show(tester, blocked);
      expect(find.widgetWithText(TextField, 'keep me'), findsOneWidget);
      expect(find.text('You blocked @alice. $_notSaved'), findsOneWidget);
      expect(_row, findsNothing);

      // The same on the next visit, which tries to save once more.
      app.router.go(AppRoutes.chats);
      await tester.pumpAndSettle();
      app.router.go(_path);
      await tester.pumpAndSettle();
      expect(find.widgetWithText(TextField, 'keep me'), findsOneWidget);
      expect(_row, findsNothing);

      app.chats.failures.clear();
      app.router.go(AppRoutes.chats);
      await tester.pumpAndSettle();
      app.router.go(_path);
      await tester.pumpAndSettle();
      expect(app.chats.drafts['c-1'], 'keep me');
      expect(_row, findsOneWidget);
    });

    testWidgets('a running send is waited for', (tester) async {
      final app = _App();
      await app.pump(tester);
      await tester.enterText(_box, 'last words');
      await tester.pump();
      final gate = app.chats.sendGate = Completer<void>();
      await tester.tap(find.byTooltip('Send'));
      app.chats.setContact(blocked);
      await _frames(tester);
      expect(_box, findsOneWidget);
      expect(_row, findsNothing);

      gate.complete();
      await tester.pumpAndSettle();
      expect(app.chats.sentTexts, ['last words']);
      expect(_box, findsNothing);
      expect(_row, findsOneWidget);
    });

    testWidgets('a send nobody knows the end of keeps the box', (tester) async {
      final app = _App();
      await app.pump(tester);
      app.chats.sendAnswers.add(const DraftSendUnknown());
      await tester.enterText(_box, 'did it go?');
      await tester.pump();
      await tester.tap(find.byTooltip('Send'));
      await app.show(tester, blocked);
      expect(find.widgetWithText(TextField, 'did it go?'), findsOneWidget);
      expect(find.textContaining('You blocked @alice. '), findsOneWidget);
      expect(_row, findsNothing);

      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(app.chats.sentTexts, ['did it go?']);
      expect(_row, findsOneWidget);
    });

    testWidgets('unblocking needs no question and brings the text back', (
      tester,
    ) async {
      final app = _App();
      app.chats.messages = {
        'c-1': [message(status: ChatMessageStatus.failed, text: 'refused')],
      };
      await app.pump(tester);
      await tester.enterText(_box, 'for later');
      await app.show(tester, blocked);

      final gate = app.contacts.changeGate = Completer<void>();
      await tester.tap(_unblock);
      await tester.tap(_unblock);
      await _frames(tester);
      expect(app.contacts.changes, ['unblock u-alice c-1']);
      expect(find.byType(AlertDialog), findsNothing);
      gate.complete();
      await _frames(tester);
      expect(_row, findsOneWidget);
      expect(_box, findsNothing);

      await app.show(tester, mayBlock);
      expect(_row, findsNothing);
      expect(find.widgetWithText(TextField, 'for later'), findsOneWidget);
      // It can be typed in, and the failed message waits for its owner.
      await tester.enterText(_box, 'for now');
      await tester.pumpAndSettle(const Duration(seconds: 1));
      expect(app.chats.drafts['c-1'], 'for now');
      expect(app.chats.retryCalls, 0);
      expect(app.chats.sentTexts, isEmpty);
      expect(
        app.chats.messages['c-1']!.single.status,
        ChatMessageStatus.failed,
      );
    });

    testWidgets('a failed unblock says so and leaves the row', (tester) async {
      final app = _App(contact: blocked);
      app.contacts.changeFailure = _notFound;
      const text = "Couldn't unblock @alice. Try again.";
      await app.pump(tester);
      await tester.tap(_unblock);
      await _frames(tester);
      expect(find.text(text), findsOneWidget);
      expect(_row, findsOneWidget);
      // The message lies over the row for its four seconds.
      await tester.pumpAndSettle(const Duration(seconds: 5));
      expect(find.text(text), findsNothing);
      await tester.tap(_unblock);
      await _frames(tester);
      expect(app.contacts.changes, hasLength(2));
    });

    testWidgets('a chat opened while blocked keeps its stored text', (
      tester,
    ) async {
      final app = _App(contact: blocked);
      app.chats.drafts['c-1'] = 'from yesterday';
      await app.pump(tester);
      expect(_row, findsOneWidget);
      expect(_box, findsNothing);
      await app.show(tester, mayBlock);
      expect(find.widgetWithText(TextField, 'from yesterday'), findsOneWidget);
      expect(app.chats.drafts['c-1'], 'from yesterday');
    });

    testWidgets('an ended contact without a block keeps the box', (
      tester,
    ) async {
      final app = _App(
        contact: const ContactState(
          blockedByMe: false,
          endedByMe: true,
          canBlock: true,
        ),
      );
      await app.pump(tester);
      expect(_box, findsOneWidget);
      expect(_row, findsNothing);
    });
  });

  // 360 dp high with a keyboard of 200: hardly more than the title bar is left.
  group('sideways over the keyboard, with the pending line and offline', () {
    setUpAll(loadGoldenFonts);

    for (final scale in [1.0, 2.0]) {
      testWidgets('nothing overflows at ${(scale * 100).round()}% text', (
        tester,
      ) async {
        tester.view
          ..devicePixelRatio = 1
          ..physicalSize = const Size(690, 360)
          ..padding = const FakeViewPadding(top: 24);
        addTearDown(tester.view.reset);
        final app = _App();
        app.contacts.changeGate = Completer<void>();
        await app.pump(tester, textScaler: TextScaler.linear(scale));
        await tester.enterText(_box, 'half a thought');
        await _openMenu(tester);
        await tester.ensureVisible(_block);
        await tester.tap(_block);
        await tester.pumpAndSettle();
        await tester.ensureVisible(_block);
        await tester.tap(_block);
        await _frames(tester);
        app.chats.setPhase(ConnectionPhase.offline);
        await tester.pump();
        await tester.pump(const Duration(seconds: 3));
        await _frames(tester);
        expect(tester.takeException(), isNull);

        tester.view.viewInsets = const FakeViewPadding(bottom: 200);
        await _frames(tester);
        expect(tester.takeException(), isNull);
        expect(_offline, findsOneWidget);
        expect(_pending, findsOneWidget);
        await tester.showKeyboard(_box);
        await tester.enterText(_box, 'a whole thought');
        await _frames(tester);
        expect(tester.takeException(), isNull);

        // Both can be reached: the line and the box move together.
        await Scrollable.ensureVisible(tester.element(_pending));
        await tester.pump();
        expect(_pending.hitTestable(), findsOneWidget);
        await Scrollable.ensureVisible(tester.element(_box));
        await tester.pump();
        expect(_box.hitTestable(), findsOneWidget);

        app.chats.setContact(blocked);
        await _frames(tester);
        expect(_row, findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('the field keeps its focus when the line comes and goes', (
      tester,
    ) async {
      final app = _App();
      await app.pump(tester);
      app.chats.failures['saveDraft'] = const RelayFailure(
        RelayErrorCode.storage,
      );
      await tester.enterText(_box, 'keep me');
      final providers = ProviderScope.containerOf(tester.element(_box));
      final field = tester.state(find.byType(EditableText));
      app.contacts.changeGate = Completer<void>();
      unawaited(
        providers
            .read(contactActionProvider('c-1').notifier)
            .setBlocked(userId: 'u-alice', blocked: true),
      );
      // The line above and the notice below come together.
      await tester.pump(const Duration(seconds: 1));
      await tester.pump();
      expect(_pending, findsOneWidget);
      expect(find.text(_notSaved), findsOneWidget);
      expect(tester.state(find.byType(EditableText)), same(field));
      app.contacts.changeGate!.complete();
      app.chats.setContact(blocked);
      await tester.pumpAndSettle();
      expect(_pending, findsNothing);
      expect(tester.state(find.byType(EditableText)), same(field));
      expect((field as EditableTextState).widget.focusNode.hasFocus, isTrue);
    });
  });

  group('large text and a screen reader', () {
    testWidgets('the row, the menu and the question fit at 200%', (
      tester,
    ) async {
      _smallPhone(tester);
      final app = _App();
      app.contacts.changeGate = Completer<void>();
      await app.pump(tester, textScaler: doubleTextScaler);
      await _openMenu(tester);
      await tester.ensureVisible(_block);
      await tester.tap(_block);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      await tester.ensureVisible(_block);
      await tester.tap(_block);
      await _frames(tester);
      expect(_pending, findsOneWidget);
      expect(tester.takeException(), isNull);
      app.chats.setContact(blocked);
      await _frames(tester);
      expect(_row, findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('the row is announced and Unblock is a button', (tester) async {
      final semantics = tester.ensureSemantics();
      await _App(contact: blocked).pump(tester);
      expect(
        tester.getSemantics(_row),
        isSemantics(label: 'You blocked @alice', isLiveRegion: true),
      );
      expect(
        tester.getSemantics(find.widgetWithText(FilledButton, 'Unblock')),
        isSemantics(label: 'Unblock', isButton: true, hasTapAction: true),
      );
      expect(
        tester.getSize(find.widgetWithText(FilledButton, 'Unblock')).height,
        greaterThanOrEqualTo(48),
      );
      semantics.dispose();
    });
  });
}
