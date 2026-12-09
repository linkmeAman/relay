import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';

import '../../../support/chat_fakes.dart';

/// Pumps the chat screens under a router shaped like the app's chat routes
/// (`design/12` §2), starting at [location].
Future<GoRouter> _pump(WidgetTester tester, String location) async {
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
        builder: (context, state) => const Text('you route'),
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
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
}
