import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';

import '../../../support/chat_fakes.dart';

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
      ],
      child: MaterialApp.router(
        theme: AppTheme.light(),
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
}
