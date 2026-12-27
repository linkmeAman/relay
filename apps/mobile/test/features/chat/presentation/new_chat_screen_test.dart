import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';
import 'dart:ui' show Tristate;

import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/services.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeChatRepository repository) => [
  chatRepositoryProvider.overrideWithValue(repository),
];

/// Pumps the new chat screen inside a router so navigation can be asserted.
Future<GoRouter> pumpRouted(
  WidgetTester tester,
  FakeChatRepository repository, {
  TextScaler textScaler = TextScaler.noScaling,
  TextDirection textDirection = TextDirection.ltr,
}) async {
  final router = GoRouter(
    initialLocation: '/new-chat',
    routes: [
      GoRoute(
        path: '/new-chat',
        name: 'newChat',
        builder: (context, state) => const NewChatScreen(),
      ),
      GoRoute(
        path: '/conversations/:conversationId',
        name: 'conversation',
        builder: (context, state) => ConversationScreen(
          conversationId: state.pathParameters['conversationId'] ?? '',
        ),
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: overrides(repository),
      child: MaterialApp.router(
        theme: AppTheme.forLook(RelayLook.fresh),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (context, inner) => MediaQuery(
          data: MediaQuery.of(context).copyWith(textScaler: textScaler),
          child: Directionality(textDirection: textDirection, child: inner!),
        ),
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

final Finder field = find.byType(TextField);

/// Types [text] and lets the 400 ms debounce and the lookup finish.
Future<void> search(WidgetTester tester, String text) async {
  await tester.enterText(field, text);
  await tester.pump(const Duration(milliseconds: 400));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('copies the signed-in username', (tester) async {
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String?;
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await pumpRouted(tester, FakeChatRepository()..myHandle = 'meera');
    expect(find.text('@meera'), findsOneWidget);
    await tester.tap(find.text('Copy username'));
    await tester.pump();
    expect(copied, 'meera');
    expect(find.text('Username copied.'), findsOneWidget);
  });

  testWidgets('omits the username when it is unknown', (tester) async {
    await pumpRouted(tester, FakeChatRepository()..myHandle = null);
    expect(find.text('Your username'), findsNothing);
    expect(find.text('Copy username'), findsNothing);
  });

  testWidgets('the username appears once it is loaded', (tester) async {
    final repository = _LoadingHandleRepository();
    addTearDown(repository.handle.close);
    await pumpRouted(tester, repository);
    expect(find.text('Your username'), findsNothing);
    expect(find.text('Copy username'), findsNothing);
    expect(find.textContaining('null'), findsNothing);

    repository.handle.add('meera');
    await tester.pumpAndSettle();
    expect(find.text('Your username'), findsOneWidget);
    expect(find.text('@meera'), findsOneWidget);
    expect(find.text('Copy username'), findsOneWidget);
  });

  testWidgets('right to left the @ stays in front of the found name', (
    tester,
  ) async {
    await pumpRouted(
      tester,
      FakeChatRepository(),
      textDirection: TextDirection.rtl,
    );
    await search(tester, 'alice');
    final row = tester.widget<RelayChatRow>(find.byType(RelayChatRow));
    expect(row.title, '\u2066@alice\u2069');
    // Read out without the marks.
    expect(row.semanticsLabel, '@alice, Tap to start chatting');
  });

  testWidgets('long username fits at 200% in right-to-left layout', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(320, 640)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final handle = 'm' * 32;
    await pumpRouted(
      tester,
      FakeChatRepository()..myHandle = handle,
      textScaler: doubleTextScaler,
      textDirection: TextDirection.rtl,
    );
    expect(find.text('\u2066@$handle\u2069'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  // Ported: "new chat shows the handle field".
  testWidgets('new chat shows the username field and the idle helper', (
    tester,
  ) async {
    await pumpRouted(tester, FakeChatRepository());
    expect(find.text('New chat'), findsWidgets);
    expect(find.widgetWithText(TextField, 'friend_username'), findsOneWidget);
    expect(find.text('@'), findsOneWidget);
    expect(
      find.text(
        'Relay finds people by their exact username. Ask your friend for '
        'theirs.',
      ),
      findsOneWidget,
    );
  });

  testWidgets('the lookup waits 400 ms after the last keystroke', (
    tester,
  ) async {
    final repository = FakeChatRepository();
    await pumpRouted(tester, repository);

    await tester.enterText(field, 'ali');
    await tester.pump(const Duration(milliseconds: 300));
    await tester.enterText(field, 'alice');
    await tester.pump(const Duration(milliseconds: 300));
    expect(repository.lookups, isEmpty);
    expect(find.text('Looking for @alice…'), findsOneWidget);

    await tester.pump(const Duration(milliseconds: 100));
    await tester.pumpAndSettle();
    expect(repository.lookups, ['alice']);
    expect(find.text('Tap to start chatting'), findsOneWidget);
  });

  testWidgets('typed capitals are lower-cased', (tester) async {
    final repository = FakeChatRepository();
    await pumpRouted(tester, repository);

    await search(tester, 'Alice');

    expect(tester.widget<TextField>(field).controller!.text, 'alice');
    expect(repository.lookups, ['alice']);
  });

  testWidgets('text that is not a username errors after 400 ms', (
    tester,
  ) async {
    final repository = FakeChatRepository();
    await pumpRouted(tester, repository);

    await tester.enterText(field, 'a!');
    await tester.pump(const Duration(milliseconds: 200));
    expect(
      find.text('Use 3-32 lower-case letters, numbers or underscores.'),
      findsNothing,
    );

    await tester.pump(const Duration(milliseconds: 200));
    expect(
      find.text('Use 3-32 lower-case letters, numbers or underscores.'),
      findsOneWidget,
    );
    expect(repository.lookups, isEmpty);
  });

  // Ported: "new chat reports a missing handle inline".
  testWidgets('new chat reports a missing username', (tester) async {
    await pumpRouted(tester, FakeChatRepository());

    await search(tester, 'nobody');

    expect(find.text("No one's using @nobody"), findsOneWidget);
    expect(
      find.text('Check the spelling, or ask your friend to sign up first.'),
      findsOneWidget,
    );
  });

  // Ported: "new chat blocks chatting with yourself".
  testWidgets('new chat blocks chatting with yourself', (tester) async {
    await pumpRouted(tester, FakeChatRepository()..selfHandles = {'myself'});

    await search(tester, 'myself');

    expect(find.text("That's you!"), findsOneWidget);
    expect(find.text("Try a friend's username instead."), findsOneWidget);
    expect(find.byType(RelayChatRow), findsNothing);
  });

  testWidgets('a stale lookup result is ignored', (tester) async {
    final gate = Completer<void>();
    final repository = FakeChatRepository()..lookupGates['alice'] = gate;
    await pumpRouted(tester, repository);

    await tester.enterText(field, 'alice');
    await tester.pump(const Duration(milliseconds: 400));
    await search(tester, 'nobody');
    gate.complete();
    await tester.pumpAndSettle();

    expect(find.text("No one's using @nobody"), findsOneWidget);
    expect(find.text('Tap to start chatting'), findsNothing);
  });

  testWidgets('a failed lookup shows a banner that retries', (tester) async {
    final repository = FakeChatRepository()
      ..failures['lookup'] = const RelayFailure(RelayErrorCode.network);
    await pumpRouted(tester, repository);

    await search(tester, 'alice');
    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );

    repository.failures.remove('lookup');
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('Tap to start chatting'), findsOneWidget);
  });

  // Ported: "new chat opens the conversation it found".
  testWidgets('tapping the result replaces New chat with the chat', (
    tester,
  ) async {
    final router = await pumpRouted(tester, FakeChatRepository());

    await search(tester, 'alice');
    await tester.tap(find.text('Tap to start chatting'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, '/conversations/c-1');
    expect(find.byType(NewChatScreen), findsNothing);
  });

  testWidgets('the keyboard submit opens the found chat', (tester) async {
    final router = await pumpRouted(tester, FakeChatRepository());

    await search(tester, 'alice');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();

    expect(router.state.uri.path, '/conversations/c-1');
  });

  testWidgets('opening a chat that is refused as your own shows self', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..failures['open'] = const RelayFailure(RelayErrorCode.invalidRequest);
    final router = await pumpRouted(tester, repository);

    await search(tester, 'alice');
    await tester.tap(find.text('Tap to start chatting'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, '/new-chat');
    expect(find.text("That's you!"), findsOneWidget);
  });

  testWidgets('new chat survives 200% text', (tester) async {
    await pumpRouted(
      tester,
      FakeChatRepository(),
      textScaler: doubleTextScaler,
    );
    await search(tester, 'alice');

    expect(tester.takeException(), isNull);
    expect(find.text('Tap to start chatting'), findsOneWidget);
  });

  testWidgets('pressing search during debounce runs lookup and opens chat', (
    tester,
  ) async {
    final router = await pumpRouted(tester, FakeChatRepository());

    await tester.enterText(field, 'alice');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();

    expect(router.state.uri.path, '/conversations/c-1');
  });

  testWidgets('editing while opening keeps the pending open and navigates', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final gate = Completer<void>();
    final repository = _GatedOpenChatRepository(gate);
    final router = await pumpRouted(tester, repository);

    await search(tester, 'alice');
    await tester.tap(find.text('Tap to start chatting'));
    await tester.pump();

    // Regression (PR7 #5): the search field and its clear button must be
    // genuinely disabled while opening (not merely covered by AbsorbPointer),
    // blocking focus, keyboard/IME input, clear taps, and semantics actions.
    expect(tester.widget<TextField>(field).enabled, isFalse);
    expect(
      tester.getSemantics(find.byType(EditableText)).flagsCollection.isEnabled,
      Tristate.isFalse,
    );
    final clearFinder = find.ancestor(
      of: find.byIcon(Icons.close_rounded),
      matching: find.byType(IconButton),
    );
    expect(tester.widget<IconButton>(clearFinder).onPressed, isNull);
    expect(
      tester.getSemantics(clearFinder).flagsCollection.isEnabled,
      Tristate.isFalse,
    );
    await tester.tap(find.byTooltip('Clear'), warnIfMissed: false);
    await tester.pump();
    expect(tester.widget<TextField>(field).controller!.text, 'alice');
    await tester.enterText(field, 'bob');
    await tester.pump();
    expect(tester.widget<TextField>(field).controller!.text, 'alice');

    gate.complete();
    await tester.pumpAndSettle();

    expect(router.state.uri.path, '/conversations/c-1');
    semantics.dispose();
  });
}

/// Answers with the signed-in username only when the test says so.
class _LoadingHandleRepository extends FakeChatRepository {
  final handle = StreamController<String?>.broadcast();

  @override
  Stream<String?> watchMyHandle() => handle.stream;
}

class _GatedOpenChatRepository extends FakeChatRepository {
  _GatedOpenChatRepository(this.openGate);

  final Completer<void> openGate;

  @override
  Future<ConversationSummary> openDirect(String handle) async {
    await openGate.future;
    return super.openDirect(handle);
  }
}
