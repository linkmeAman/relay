import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_fab.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/application/conversation_controller.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/saved_messages_fake.dart';

/// Pumps the chat screens under a router shaped like the app's chat routes
/// (`design/12` §2), starting at [location].
Future<GoRouter> _pump(
  WidgetTester tester,
  String location, {
  FakeChatRepository? repository,
}) async {
  final router = GoRouter(
    initialLocation: location,
    routes: [
      GoRoute(
        path: AppRoutes.chats,
        name: AppRoutes.chatsName,
        builder: (context, state) => const ChatsScreen(),
        routes: [
          GoRoute(
            path: AppRoutes.newChatSegment,
            name: AppRoutes.newChatName,
            builder: (context, state) => const NewChatScreen(),
          ),
        ],
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        builder: (context, state) => ConversationScreen(
          conversationId:
              state.pathParameters[AppRoutes.conversationIdParam] ?? '',
        ),
        routes: [
          GoRoute(
            path: AppRoutes.chatInfoSegment,
            name: AppRoutes.chatInfoName,
            builder: (context, state) => ChatInfoScreen(
              conversationId:
                  state.pathParameters[AppRoutes.conversationIdParam] ?? '',
            ),
          ),
        ],
      ),
      GoRoute(
        path: AppRoutes.you,
        name: AppRoutes.youName,
        // A page of its own, so a snackbar can show on it.
        builder: (context, state) => const Scaffold(body: Text('you route')),
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        chatRepositoryProvider.overrideWithValue(
          repository ?? FakeChatRepository(),
        ),
        savedMessagesRepositoryProvider.overrideWithValue(
          FakeSavedMessagesRepository(),
        ),
      ],
      child: MaterialApp.router(
        theme: AppTheme.forLook(RelayLook.fresh),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

/// Two chats without messages, so every text on screen is the composer's.
FakeChatRepository _twoChats() => FakeChatRepository()
  ..conversations = [
    conversation(preview: null, kind: PreviewKind.none),
    conversation(
      id: 'c-2',
      peerHandle: 'bob',
      preview: null,
      kind: PreviewKind.none,
    ),
  ]
  ..messages = {'c-1': const [], 'c-2': const []};

Future<void> _open(WidgetTester tester, String handle) async {
  await tester.tap(find.text('@$handle'));
  await tester.pumpAndSettle();
  expect(find.byType(ConversationScreen), findsOneWidget);
}

Future<void> _leave(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Back'));
  await tester.pumpAndSettle();
  expect(find.byType(ConversationScreen), findsNothing);
}

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(find.byType(TextField), text);
  await tester.pump();
}

Future<void> _send(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Send'));
  await tester.pump();
}

String _composerText(WidgetTester tester) =>
    tester.widget<TextField>(find.byType(TextField)).controller!.text;

VoidCallback? _sendAction(WidgetTester tester) => tester
    .widget<IconButton>(
      find.ancestor(
        of: find.byTooltip('Send'),
        matching: find.byType(IconButton),
      ),
    )
    .onPressed;

const String _infoPath = '/conversations/c-1/info';

final Finder _header = find.bySemanticsLabel('Chat info for @alice');
final Finder _more = find.byTooltip('More chat options');

/// The chat's own bar: Chats, below, has an avatar and names too.
Finder _inBar(Finder matching) => find.descendant(
  of: find.descendant(
    of: find.byType(ConversationScreen),
    matching: find.byType(AppBar),
  ),
  matching: matching,
);

/// Every way from an open chat to its info page.
final Map<String, Future<void> Function(WidgetTester)> _waysIn = {
  'the picture': (tester) => tester.tap(_inBar(find.text('AL'))),
  'the name': (tester) => tester.tap(_inBar(find.text('@alice'))),
  'the arrow': (tester) =>
      tester.tap(_inBar(find.byIcon(Icons.chevron_right_rounded))),
  'the options': (tester) async {
    await tester.tap(_more);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Chat info'));
  },
};

/// One info page exists, covered pages included, and one step back leaves it.
Future<void> _expectOnePage(WidgetTester tester, GoRouter router) async {
  await tester.pumpAndSettle();
  expect(router.state.uri.path, _infoPath);
  expect(find.byType(ChatInfoScreen, skipOffstage: false), findsOneWidget);
  router.pop();
  await tester.pumpAndSettle();
  expect(router.state.uri.path, '/conversations/c-1');
  expect(find.byType(ChatInfoScreen, skipOffstage: false), findsNothing);
}

void main() {
  testWidgets('the avatar on Chats opens You', (tester) async {
    final router = await _pump(tester, AppRoutes.chats);

    final avatar = find.byType(RelayAvatarButton);
    expect(tester.widget<RelayAvatarButton>(avatar).tooltip, 'You');
    await tester.tap(avatar);
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.you);
    expect(router.canPop(), isTrue);
  });

  testWidgets('the New chat button opens New chat over Chats', (tester) async {
    final router = await _pump(tester, AppRoutes.chats);

    await tester.tap(find.text('New chat'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.newChat);
    router.pop();
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.chats);
  });

  testWidgets('a chat row opens the chat and back returns to Chats', (
    tester,
  ) async {
    final router = await _pump(tester, AppRoutes.chats);

    await tester.tap(find.text('@alice'));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, '/conversations/c-1');

    await tester.tap(find.byTooltip('Back'));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.chats);
  });

  for (final (name, target, path) in [
    ('a chat row', find.text('@alice'), '/conversations/c-1'),
    ('the avatar', find.byType(RelayAvatarButton), AppRoutes.you),
    ('New chat', find.byType(RelayFab), AppRoutes.newChat),
  ]) {
    testWidgets('two quick taps on $name open one page', (tester) async {
      final router = await _pump(tester, AppRoutes.chats);
      // The second round shows that it opens again after going back.
      for (var round = 0; round < 2; round += 1) {
        await tester.tap(target);
        await tester.tap(target);
        await tester.pumpAndSettle();
        expect(router.state.uri.path, path);
        router.pop();
        await tester.pumpAndSettle();
        expect(router.state.uri.path, AppRoutes.chats);
        expect(router.canPop(), isFalse);
      }
    });
  }

  testWidgets('two quick taps on Start a chat open one page', (tester) async {
    final router = await _pump(
      tester,
      AppRoutes.chats,
      repository: FakeChatRepository()..conversations = [],
    );
    final start = find.byType(RelayButton);
    await tester.tap(start);
    await tester.tap(start);
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.newChat);
    router.pop();
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.chats);
    expect(router.canPop(), isFalse);
  });

  testWidgets('New chat is replaced by the chat it opens', (tester) async {
    final router = await _pump(tester, AppRoutes.newChat);

    await tester.enterText(find.byType(TextField), 'alice');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Tap to start chatting'));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, '/conversations/c-1');

    await tester.tap(find.byTooltip('Back'));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, AppRoutes.chats);
    expect(find.byType(NewChatScreen), findsNothing);
  });

  testWidgets('back from a cold-opened chat goes to Chats', (tester) async {
    final router = await _pump(tester, '/conversations/c-1');
    expect(router.canPop(), isFalse);

    await tester.tap(find.byTooltip('Back'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.chats);
  });

  testWidgets('system back from a cold-opened chat goes to Chats', (
    tester,
  ) async {
    final router = await _pump(tester, '/conversations/c-1');

    final handled = await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();

    expect(handled, isTrue);
    expect(router.state.uri.path, AppRoutes.chats);
  });

  group('chat info (design/12 §4)', () {
    for (final MapEntry(key: name, value: enter) in _waysIn.entries) {
      testWidgets('CI-31, CI-38 $name opens it over the chat, and the way back '
          'is chat, then Chats', (tester) async {
        final router = await _pump(tester, AppRoutes.chats);
        await _open(tester, 'alice');
        await enter(tester);
        await tester.pumpAndSettle();
        expect(router.state.uri.path, _infoPath);
        expect(find.byType(ChatInfoScreen), findsOneWidget);
        expect(find.text('Copy username'), findsOneWidget);

        await tester.tap(find.byTooltip('Back'));
        await tester.pumpAndSettle();
        expect(router.state.uri.path, '/conversations/c-1');
        await tester.tap(find.byTooltip('Back'));
        await tester.pumpAndSettle();
        expect(router.state.uri.path, AppRoutes.chats);
      });

      testWidgets('CI-89, CI-91 text and cursor survive the way by $name', (
        tester,
      ) async {
        await _pump(tester, AppRoutes.chats, repository: _twoChats());
        await _open(tester, 'alice');
        await _type(tester, 'Line one\nline two\nline three');
        tester.widget<TextField>(find.byType(TextField)).controller!.selection =
            const TextSelection.collapsed(offset: 12);

        await enter(tester);
        await tester.pumpAndSettle();
        expect(find.byType(ChatInfoScreen), findsOneWidget);
        await tester.tap(find.byTooltip('Back'));
        await tester.pumpAndSettle();

        final field = tester.widget<TextField>(find.byType(TextField));
        expect(field.controller!.text, 'Line one\nline two\nline three');
        expect(field.controller!.selection.baseOffset, 12);
      });
    }

    testWidgets('CI-35 two taps on the header open one page', (tester) async {
      final router = await _pump(tester, AppRoutes.chats);
      await _open(tester, 'alice');
      await tester.tap(_header);
      await tester.tap(_header);
      await _expectOnePage(tester, router);

      // The button works again, also twice with a frame in between.
      await tester.tap(_header);
      await tester.pump(const Duration(milliseconds: 16));
      await tester.tap(_header, warnIfMissed: false);
      await _expectOnePage(tester, router);
    });

    testWidgets('CI-35 header and option, or the option twice, open one page', (
      tester,
    ) async {
      final router = await _pump(tester, AppRoutes.chats);
      await _open(tester, 'alice');
      await tester.tap(_more);
      await tester.pumpAndSettle();
      final infoPosition = tester.getCenter(find.text('Chat info'));
      await tester.tapAt(infoPosition);
      await tester.tapAt(infoPosition);
      await _expectOnePage(tester, router);

      await tester.tap(_header);
      await tester.tap(_more);
      await tester.pumpAndSettle();
      if (find.text('Chat options').evaluate().isNotEmpty) {
        await tester.tap(find.text('Chat info').last);
      }
      await _expectOnePage(tester, router);
    });

    testWidgets('CI-39 the header reacts up to the edge of its 48 dp', (
      tester,
    ) async {
      final router = await _pump(tester, AppRoutes.chats);
      await _open(tester, 'alice');
      final name = tester.getRect(_inBar(find.text('@alice')));
      for (final dy in [-22.0, 22.0]) {
        await tester.tapAt(name.center + Offset(0, dy));
        await _expectOnePage(tester, router);
      }
    });

    testWidgets('CI-40 the empty bar next to a short name does nothing', (
      tester,
    ) async {
      final router = await _pump(tester, AppRoutes.chats);
      await _open(tester, 'alice');
      final hint = tester.getRect(
        _inBar(find.byIcon(Icons.chevron_right_rounded)),
      );
      final more = tester.getRect(_more);
      expect(more.left - hint.right, greaterThan(200));
      await tester.tapAt(Offset((hint.right + more.left) / 2, hint.center.dy));
      await tester.pumpAndSettle();
      expect(router.state.uri.path, '/conversations/c-1');
    });

    testWidgets('CI-52 system back closes the options and stays in the chat', (
      tester,
    ) async {
      final router = await _pump(tester, AppRoutes.chats);
      await _open(tester, 'alice');
      await tester.tap(_more);
      await tester.pumpAndSettle();
      expect(find.text('Chat options'), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Chat options'), findsNothing);
      expect(router.state.uri.path, '/conversations/c-1');
    });

    testWidgets('CI-124 it works with a keyboard', (tester) async {
      final router = await _pump(tester, AppRoutes.chats);
      await _open(tester, 'alice');
      Future<void> press(LogicalKeyboardKey key) async {
        await tester.sendKeyEvent(key);
        await tester.pumpAndSettle();
      }

      bool focused(Finder finder) {
        final context = FocusManager.instance.primaryFocus?.context;
        if (context == null) return false;
        final at = tester.getRect(finder).center;
        final box = context.findRenderObject()! as RenderBox;
        return (box.localToGlobal(Offset.zero) & box.size).contains(at) &&
            box.size.height < 100;
      }

      Future<void> tabTo(Finder finder) async {
        for (var i = 0; i < 12 && !focused(finder); i += 1) {
          await press(LogicalKeyboardKey.tab);
        }
        expect(focused(finder), isTrue);
      }

      await tabTo(_inBar(find.text('@alice')));
      await press(LogicalKeyboardKey.enter);
      expect(router.state.uri.path, _infoPath);
      await tabTo(find.byTooltip('Back'));
      await press(LogicalKeyboardKey.enter);
      expect(router.state.uri.path, '/conversations/c-1');

      await tabTo(_more);
      await press(LogicalKeyboardKey.enter);
      expect(find.text('Chat options'), findsOneWidget);
      await press(LogicalKeyboardKey.escape);
      expect(find.text('Chat options'), findsNothing);

      await tabTo(_more);
      await press(LogicalKeyboardKey.enter);
      await tabTo(find.text('Chat info'));
      await press(LogicalKeyboardKey.enter);
      expect(router.state.uri.path, _infoPath);
    });
  });

  group('text kept when leaving a chat (UX-30)', () {
    testWidgets('it is still there after leaving and returning', (
      tester,
    ) async {
      await _pump(tester, AppRoutes.chats, repository: _twoChats());

      await _open(tester, 'alice');
      await _type(tester, 'Half a thought');
      await _leave(tester);
      await _open(tester, 'alice');

      expect(_composerText(tester), 'Half a thought');
      expect(_sendAction(tester), isNotNull);
    });

    testWidgets('a send that fails after leaving keeps the text', (
      tester,
    ) async {
      final repository = _twoChats()
        ..sendGate = Completer<void>()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _send(tester);
      await _leave(tester);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      await _open(tester, 'alice');

      expect(repository.sentTexts, ['Hello there']);
      expect(_composerText(tester), 'Hello there');
      expect(_sendAction(tester), isNotNull);
    });

    testWidgets('a send that succeeds after leaving removes the text', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _send(tester);
      await _leave(tester);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      await _open(tester, 'alice');

      expect(repository.sentTexts, ['Hello there']);
      expect(_composerText(tester), isEmpty);
    });

    testWidgets('Send stays off after coming back until the send has ended', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _send(tester);
      await _leave(tester);
      await _open(tester, 'alice');

      expect(_composerText(tester), 'Hello there');
      expect(_sendAction(tester), isNull);
      await tester.tap(find.byTooltip('Send'), warnIfMissed: false);
      await tester.tap(find.byTooltip('Send'), warnIfMissed: false);
      await tester.pump();
      expect(repository.sentTexts, ['Hello there']);

      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      expect(_composerText(tester), isEmpty);
      expect(repository.sentTexts, ['Hello there']);
    });

    testWidgets('a double tap on Send after coming back sends once', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _leave(tester);
      await _open(tester, 'alice');
      final send = _sendAction(tester)!;
      send();
      send();
      await tester.pump();
      repository.sendGate!.complete();
      await tester.pumpAndSettle();

      expect(repository.sentTexts, ['Hello there']);
      expect(_composerText(tester), isEmpty);
    });

    testWidgets('text added while a send runs stays, without the sent part', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello');
      await _send(tester);
      await _leave(tester);
      await _open(tester, 'alice');
      await _type(tester, 'Hello, and more');
      await _leave(tester);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      await _open(tester, 'alice');

      expect(repository.sentTexts, ['Hello']);
      expect(_composerText(tester), ', and more');
    });

    testWidgets('other text typed while a send runs is not touched', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello');
      await _send(tester);
      await _type(tester, 'Something else');
      await _leave(tester);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      await _open(tester, 'alice');

      expect(_composerText(tester), 'Something else');
    });

    testWidgets('text deleted and typed again while a send runs is kept', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello');
      await _send(tester);
      await _type(tester, '');
      await _type(tester, 'Hello again');
      repository.sendGate!.complete();
      await tester.pumpAndSettle();

      expect(repository.sentTexts, ['Hello']);
      expect(_composerText(tester), 'Hello again');
    });

    testWidgets('the same text typed again while a send runs is kept', (
      tester,
    ) async {
      final repository = _twoChats()..sendGate = Completer<void>();
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello');
      await _send(tester);
      await _type(tester, 'Hell');
      await _type(tester, 'Hello');
      await _leave(tester);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      await _open(tester, 'alice');

      expect(repository.sentTexts, ['Hello']);
      expect(_composerText(tester), 'Hello');
    });

    testWidgets('a send that fails after coming back says so once', (
      tester,
    ) async {
      final repository = _twoChats()
        ..sendGate = Completer<void>()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _send(tester);
      await _leave(tester);
      await _open(tester, 'alice');
      expect(find.byType(SnackBar), findsNothing);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();

      expect(
        find.descendant(
          of: find.byType(SnackBar),
          matching: find.text("Your local data couldn't be opened. Try again."),
        ),
        findsOneWidget,
      );
      expect(_composerText(tester), 'Hello there');

      // Nothing waits behind it, and coming back doesn't repeat it.
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsNothing);
      await _leave(tester);
      await _open(tester, 'alice');
      expect(find.byType(SnackBar), findsNothing);
    });

    testWidgets('a send that fails with no chat open shows no message', (
      tester,
    ) async {
      final repository = _twoChats()
        ..sendGate = Completer<void>()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _send(tester);
      await _leave(tester);
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsNothing);
      await _open(tester, 'alice');

      expect(find.byType(SnackBar), findsNothing);
      expect(_composerText(tester), 'Hello there');
    });

    testWidgets(
      'a send that fails while the chat is closing shows no message',
      (tester) async {
        final repository = _twoChats()
          ..sendGate = Completer<void>()
          ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
        await _pump(tester, AppRoutes.chats, repository: repository);

        await _open(tester, 'alice');
        await _type(tester, 'Hello there');
        await _send(tester);
        await tester.tap(find.byTooltip('Back'));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 50));
        // Still on screen, moving away.
        expect(find.byType(ConversationScreen), findsOneWidget);
        repository.sendGate!.complete();
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 50));
        expect(find.byType(ConversationScreen), findsOneWidget);
        expect(find.byType(SnackBar), findsNothing);
        await tester.pumpAndSettle();
        expect(find.byType(ConversationScreen), findsNothing);
        expect(find.byType(SnackBar), findsNothing);

        // Nor later: not on return, and not when a page over the chat closes.
        await _open(tester, 'alice');
        expect(find.byType(SnackBar), findsNothing);
        expect(_composerText(tester), 'Hello there');
        final chat = tester.element(find.byType(ConversationScreen));
        unawaited(GoRouter.of(chat).pushNamed(AppRoutes.youName));
        await tester.pumpAndSettle();
        GoRouter.of(chat).pop();
        await tester.pumpAndSettle();
        expect(find.byType(SnackBar), findsNothing);
      },
    );

    for (final (name, settled) in [
      ('covered', true),
      ('being covered', false),
    ]) {
      testWidgets('a send that fails while the chat is $name says so once, '
          'after the page over it has closed', (tester) async {
        final repository = _twoChats()
          ..sendGate = Completer<void>()
          ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
        final router = await _pump(
          tester,
          AppRoutes.chats,
          repository: repository,
        );

        await _open(tester, 'alice');
        await _type(tester, 'Hello there');
        await _send(tester);
        unawaited(router.pushNamed(AppRoutes.youName));
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 50));
        if (settled) await tester.pumpAndSettle();
        repository.sendGate!.complete();
        await tester.pumpAndSettle();
        expect(find.text('you route'), findsOneWidget);
        expect(find.byType(SnackBar), findsNothing);

        router.pop();
        await tester.pumpAndSettle();
        expect(find.byType(SnackBar), findsOneWidget);
        expect(_composerText(tester), 'Hello there');
        await tester.pump(const Duration(seconds: 10));
        await tester.pumpAndSettle();
        expect(find.byType(SnackBar), findsNothing);
      });
    }

    testWidgets('a send that fails under a dialog says so after it closed', (
      tester,
    ) async {
      final repository = _twoChats()
        ..sendGate = Completer<void>()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      await _pump(tester, AppRoutes.chats, repository: repository);

      await _open(tester, 'alice');
      await _type(tester, 'Hello there');
      await _send(tester);
      final chat = tester.element(find.byType(ConversationScreen));
      unawaited(
        showDialog<void>(context: chat, builder: (_) => const Text('dialog')),
      );
      await tester.pumpAndSettle();
      repository.sendGate!.complete();
      await tester.pumpAndSettle();
      expect(find.text('dialog'), findsOneWidget);
      expect(find.byType(SnackBar), findsNothing);

      Navigator.of(chat, rootNavigator: true).pop();
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsOneWidget);
      expect(_composerText(tester), 'Hello there');
    });

    testWidgets('each failed send says so, in the same chat again', (
      tester,
    ) async {
      final repository = _twoChats()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      await _pump(tester, AppRoutes.chats, repository: repository);
      await _open(tester, 'alice');
      await _type(tester, 'Hello there');

      for (var i = 0; i < 2; i += 1) {
        await _send(tester);
        await tester.pumpAndSettle();
        expect(find.byType(SnackBar), findsOneWidget);
        await tester.pump(const Duration(seconds: 10));
        await tester.pumpAndSettle();
        expect(find.byType(SnackBar), findsNothing);
      }
    });

    testWidgets('each chat keeps its own text', (tester) async {
      await _pump(tester, AppRoutes.chats, repository: _twoChats());

      await _open(tester, 'alice');
      await _type(tester, 'For Alice');
      await _leave(tester);
      await _open(tester, 'bob');
      expect(_composerText(tester), isEmpty);
      await _type(tester, 'For Bob');
      await _leave(tester);

      await _open(tester, 'alice');
      expect(_composerText(tester), 'For Alice');
      await _leave(tester);
      await _open(tester, 'bob');
      expect(_composerText(tester), 'For Bob');
    });

    testWidgets('a link into another chat does not carry the text over', (
      tester,
    ) async {
      final repository = _twoChats();
      final router = await _pump(
        tester,
        '/conversations/c-1',
        repository: repository,
      );
      await _type(tester, 'For Alice');

      router.go('/conversations/c-2');
      await tester.pumpAndSettle();
      expect(_composerText(tester), isEmpty);
      await _type(tester, 'For Bob');
      await _send(tester);
      await tester.pumpAndSettle();
      expect(repository.messages['c-1'], isEmpty);
      expect(repository.messages['c-2'], hasLength(1));

      router.go('/conversations/c-1');
      await tester.pumpAndSettle();
      expect(_composerText(tester), 'For Alice');
    });

    for (final (name, text) in [
      ('spaces', '   '),
      ('line breaks', '\n \n'),
      ('tabs', '\t\t'),
    ]) {
      testWidgets('only $name are not kept', (tester) async {
        await _pump(tester, AppRoutes.chats, repository: _twoChats());

        await _open(tester, 'alice');
        await _type(tester, text);
        await _leave(tester);
        await _open(tester, 'alice');

        expect(_composerText(tester), isEmpty);
      });
    }

    testWidgets('text the user deleted does not come back', (tester) async {
      await _pump(tester, AppRoutes.chats, repository: _twoChats());

      await _open(tester, 'alice');
      await _type(tester, 'Never mind');
      await _leave(tester);
      await _open(tester, 'alice');
      await _type(tester, '');
      await _leave(tester);
      await _open(tester, 'alice');

      expect(_composerText(tester), isEmpty);
    });
  });

  group('unsent text in the chat list (ADR-061)', () {
    /// The rows in their order, with the time each one shows.
    List<(String, String?)> rows(WidgetTester tester) => [
      for (final row in tester.widgetList<RelayChatRow>(
        find.byType(RelayChatRow),
      ))
        (row.title, row.time),
    ];

    testWidgets('DT-63 leaving while the save hangs: the old line, then the '
        'last text', (tester) async {
      final repository = _twoChats()..drafts['c-1'] = 'Half a';
      await _pump(tester, AppRoutes.chats, repository: repository);
      expect(find.text('Half a'), findsOneWidget);

      await _open(tester, 'alice');
      final gate = repository.draftGate = Completer<void>();
      await _type(tester, 'Half a thought');
      await _leave(tester);
      expect(repository.draftCalls.last, 'leave Half a thought');
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('Half a'), findsOneWidget);

      gate.complete();
      await tester.pumpAndSettle();
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('Half a thought'), findsOneWidget);
    });

    testWidgets('DT-64 typing saves, but the list below the chat is not read '
        'again before the chat is left', (tester) async {
      final repository = _twoChats();
      await _pump(tester, AppRoutes.chats, repository: repository);
      await _open(tester, 'alice');
      final reads = repository.listReads;
      repository.draftCalls.clear();

      var text = '';
      for (var step = 0; step < 100; step += 1) {
        text += 'a';
        await _type(tester, text);
        await tester.pump(const Duration(milliseconds: 100));
      }
      await tester.pump(DraftSaveTimes.pause);
      expect(repository.drafts['c-1'], text);
      expect(repository.draftCalls.length, greaterThan(2));
      expect(repository.draftCalls, everyElement(startsWith('save ')));
      expect(find.byType(ChatsScreen, skipOffstage: false), findsOneWidget);
      expect(repository.listReads, reads);

      await _leave(tester);
      expect(repository.listReads, reads + 1);
      expect(find.text('${'a' * 80}…'), findsOneWidget);
    });

    testWidgets('DT-65 a draft that is sent or emptied leaves its row, which '
        'keeps its place and time', (tester) async {
      final repository = _twoChats()
        ..drafts.addAll({'c-1': 'For Alice', 'c-2': 'For Bob'});
      await _pump(tester, AppRoutes.chats, repository: repository);
      final before = rows(tester);
      expect(before, hasLength(2));
      expect(find.text('Draft:'), findsNWidgets(2));

      await _open(tester, 'alice');
      await _send(tester);
      await tester.pumpAndSettle();
      await _leave(tester);
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('You: For Alice'), findsOneWidget);
      expect(find.text('For Bob'), findsOneWidget);
      expect(rows(tester), before);

      await _open(tester, 'bob');
      await _type(tester, '');
      await _leave(tester);
      expect(find.text('Draft:'), findsNothing);
      expect(find.text('For Bob'), findsNothing);
      expect(find.text('No messages yet'), findsOneWidget);
      expect(rows(tester), before);
    });

    testWidgets('DT-65 unread messages go first until they are read', (
      tester,
    ) async {
      final repository = _twoChats()
        ..conversations = [
          conversation(preview: 'Are you there?', unread: 1, lastSequence: 1),
        ]
        ..messages = {
          'c-1': [message(mine: false, text: 'Are you there?', sequence: 1)],
        }
        ..drafts['c-1'] = 'Yes, I';
      await _pump(tester, AppRoutes.chats, repository: repository);
      expect(find.text('Draft:'), findsNothing);
      expect(find.text('Are you there?'), findsOneWidget);

      await _open(tester, 'alice');
      await tester.pump(ConversationController.markReadDebounce * 2);
      await tester.pumpAndSettle();
      expect(repository.markedRead, isNotEmpty);
      await _leave(tester);
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('Yes, I'), findsOneWidget);
      expect(find.text('Are you there?'), findsNothing);
    });

    testWidgets('text typed on during a send shows once the chat is left', (
      tester,
    ) async {
      final repository = _twoChats();
      await _pump(tester, AppRoutes.chats, repository: repository);
      await _open(tester, 'alice');
      await _type(tester, 'Hello');
      await tester.pump(DraftSaveTimes.pause);
      final gate = repository.draftGate = Completer<void>();
      repository.sendAnswers.add(
        const DraftSent(nextSendId: 'c-1-send-9', draftKept: true),
      );
      await _send(tester);
      await _type(tester, 'Hello and more');
      repository.draftGate = null;
      gate.complete();
      await tester.pumpAndSettle();
      expect(_composerText(tester).trim(), 'and more');

      await _leave(tester);
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('and more'), findsOneWidget);
    });

    testWidgets('a send without an answer: the stored draft, and the message '
        'once its repeat is answered', (tester) async {
      final repository = _twoChats();
      await _pump(tester, AppRoutes.chats, repository: repository);
      await _open(tester, 'alice');
      await _type(tester, 'Hello');
      await tester.pump(DraftSaveTimes.pause);
      repository.sendAnswers.add(const DraftSendUnknown());
      await _send(tester);
      await tester.pumpAndSettle();
      await _leave(tester);
      expect(find.text('Draft:'), findsOneWidget);
      expect(find.text('Hello'), findsOneWidget);

      await _open(tester, 'alice');
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(repository.sentTexts, ['Hello']);
      await _leave(tester);
      expect(find.text('Draft:'), findsNothing);
      expect(find.text('You: Hello'), findsOneWidget);
    });

    for (final (name, act) in [
      (
        'deleted',
        (WidgetTester tester) async {
          await tester.tap(find.text('Delete'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Delete').last);
        },
      ),
      (
        'sent by "Try again"',
        (WidgetTester tester) => tester.tap(find.text('Try again')),
      ),
    ]) {
      testWidgets('"Not sent" goes first until that message is $name', (
        tester,
      ) async {
        final repository = _twoChats()
          ..conversations = [
            conversation(
              preview: 'Never left',
              kind: PreviewKind.self,
              state: PreviewState.failed,
            ),
          ]
          ..messages = {
            'c-1': [
              message(text: 'Never left', status: ChatMessageStatus.failed),
            ],
          }
          ..drafts['c-1'] = 'Half a thought';
        await _pump(tester, AppRoutes.chats, repository: repository);
        expect(find.text('Not sent'), findsOneWidget);
        expect(find.text('Draft:'), findsNothing);

        await _open(tester, 'alice');
        await tester.tap(find.text('Not sent · Tap for options'));
        await tester.pumpAndSettle();
        await act(tester);
        await tester.pumpAndSettle();
        expect(find.text('Not sent · Tap for options'), findsNothing);
        await _leave(tester);
        expect(find.text('Not sent'), findsNothing);
        expect(find.text('Draft:'), findsOneWidget);
        expect(find.text('Half a thought'), findsOneWidget);
      });
    }
  });
}
