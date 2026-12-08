import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';

import '../../../support/chat_fakes.dart';

List<Override> overrides(FakeChatRepository repository) => [
  chatRepositoryProvider.overrideWithValue(repository),
];

/// Pumps the new chat screen inside a router so navigation can be asserted.
Future<GoRouter> pumpRouted(
  WidgetTester tester,
  FakeChatRepository repository,
) async {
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

void main() {
  testWidgets('new chat shows the handle field', (tester) async {
    await pumpRouted(tester, FakeChatRepository());
    expect(find.text('New chat'), findsWidgets);
    expect(find.text('Handle'), findsOneWidget);
  });

  testWidgets('new chat reports a missing handle inline', (tester) async {
    await pumpRouted(
      tester,
      FakeChatRepository()
        ..failures['open'] = const RelayFailure(RelayErrorCode.notFound),
    );

    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'nobody');
    await tester.tap(find.widgetWithText(FilledButton, 'Start chat'));
    await tester.pumpAndSettle();

    expect(find.text('No user matches that handle.'), findsOneWidget);
  });

  testWidgets('new chat blocks chatting with yourself', (tester) async {
    await pumpRouted(tester, FakeChatRepository()..selfHandles = {'myself'});

    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'myself');
    await tester.tap(find.widgetWithText(FilledButton, 'Start chat'));
    await tester.pumpAndSettle();

    expect(find.text('That is your own handle.'), findsOneWidget);
  });

  testWidgets('new chat opens the conversation it found', (tester) async {
    final router = await pumpRouted(tester, FakeChatRepository());

    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
    await tester.tap(find.widgetWithText(FilledButton, 'Start chat'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, '/conversations/c-1');
  });
}
