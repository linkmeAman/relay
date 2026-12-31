import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/together/together_extras.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/domain/message_card.dart';
import 'package:relay/features/chat/presentation/chat_extras.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/reminders/presentation/widgets/new_reminder_sheet.dart';
import 'package:relay/features/reminders/presentation/widgets/reminder_card.dart';
import 'package:relay/features/reminders/presentation/widgets/reminders_tile.dart';

import '../../support/chat_fakes.dart';
import '../../support/reminder_fakes.dart';

/// Chats and one chat with the real tiles, cards and sheet in them.
class _Together {
  _Together({this.reminders = true});

  final bool reminders;
  final chat = FakeChatRepository();
  final list = FakeRemindersRepository();

  late final GoRouter router = GoRouter(
    initialLocation: '/chat',
    routes: [
      GoRoute(path: '/', builder: (_, _) => const ChatsScreen()),
      GoRoute(
        path: '/chat',
        builder: (_, _) => const ConversationScreen(conversationId: 'c-1'),
      ),
      GoRoute(
        path: AppRoutes.reminders,
        name: AppRoutes.remindersName,
        builder: (_, _) => const Text('REMINDERS'),
      ),
    ],
  );

  Future<void> pump(
    WidgetTester tester, {
    String location = '/chat',
    double textScale = 1,
    Size size = const Size(392, 800),
  }) async {
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    addTearDown(router.dispose);
    router.go(location);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          chatRepositoryProvider.overrideWithValue(chat),
          ...reminderOverrides(list),
          chatExtrasProvider.overrideWithValue(
            reminders ? const TogetherExtras() : null,
          ),
        ],
        child: MaterialApp.router(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, inner) => MediaQuery(
            data: MediaQuery.of(context).copyWith(
              textScaler: TextScaler.linear(textScale),
              disableAnimations: true,
            ),
            child: inner!,
          ),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  void show(MessageCard card, {bool mine = false}) => chat.setMessages('c-1', [
    ChatMessage(
      id: 'm-1',
      clientMessageId: 'm-1-client',
      conversationId: 'c-1',
      senderIsMe: mine,
      text: 'the text of the message',
      sentAt: DateTime(2026, 12, 31, 9, 41),
      status: ChatMessageStatus.sent,
      sequence: 1,
      card: card,
    ),
  ]);
}

final _shared = SharedReminderCard(
  reminderId: 'r-1',
  text: 'Buy oat milk',
  dueAt: DateTime(2026, 12, 31, 18),
);

void main() {
  late AppLocalizations l10n;
  setUpAll(
    () async => l10n = await AppLocalizations.delegate.load(const Locale('en')),
  );

  Future<void> openMenu(WidgetTester tester) async {
    await tester.tap(find.byTooltip(l10n.chatAdd));
    await tester.pumpAndSettle();
  }

  testWidgets('Chats shows the reminder tile and opens its page', (
    tester,
  ) async {
    final app = _Together();
    await app.pump(tester, location: '/');
    await tester.tap(find.byType(RemindersTile));
    await tester.pumpAndSettle();
    expect(find.text('REMINDERS'), findsOneWidget);
  });

  testWidgets('the tile fits a small screen with large text', (tester) async {
    await _Together().pump(
      tester,
      location: '/',
      size: const Size(320, 640),
      textScale: 2,
    );
    expect(find.byType(RemindersTile), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('without alarms a shared reminder stays text', (tester) async {
    final app = _Together(reminders: false)..show(_shared);
    await app.pump(tester);
    expect(find.byType(ReminderCard), findsNothing);
    expect(find.text('the text of the message'), findsOneWidget);
    expect(find.byTooltip(l10n.chatAdd), findsNothing);
  });

  testWidgets('a shared reminder is added from its card', (tester) async {
    final app = _Together()..show(_shared);
    await app.pump(tester);
    expect(find.byType(ReminderCard), findsOneWidget);
    await tester.tap(find.text(l10n.remindersCardAdd));
    await tester.pumpAndSettle();
    expect(app.list.calls, ['accept r-1']);
    expect(app.list.reminders.single.conversationId, 'c-1');
  });

  testWidgets('a new reminder starts from the menu and from a message', (
    tester,
  ) async {
    final app = _Together();
    await app.pump(tester);
    await openMenu(tester);
    await tester.tap(find.text(l10n.remindersNew));
    await tester.pumpAndSettle();
    expect(find.byType(NewReminderSheet), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();

    await tester.longPress(find.text('See you at 12'));
    await tester.pumpAndSettle();
    await tester.tap(find.text(l10n.chatRemindMe));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(NewReminderSheet),
        matching: find.text('See you at 12'),
      ),
      findsOneWidget,
    );
  });

  for (final (name, contact, deleted, canShare) in [
    (
      'normal',
      const ContactState(blockedByMe: false, endedByMe: false, canBlock: true),
      false,
      true,
    ),
    ('missing state', null, false, true),
    (
      'blocked',
      const ContactState(blockedByMe: true, endedByMe: false, canBlock: true),
      false,
      false,
    ),
    (
      'ended',
      const ContactState(blockedByMe: false, endedByMe: true, canBlock: true),
      false,
      false,
    ),
    ('deleted', null, true, false),
  ]) {
    testWidgets('sharing a reminder in a $name chat', (tester) async {
      final app = _Together();
      app.chat.conversations = [
        conversation(contact: contact, peerDeleted: deleted),
      ];
      await app.pump(tester);
      const TogetherExtras().remindMe(
        tester.element(find.byType(ConversationScreen)),
        'c-1',
        'Remember this',
      );
      await tester.pumpAndSettle();
      expect(find.byType(NewReminderSheet), findsOneWidget);
      expect(
        tester
            .widget<NewReminderSheet>(find.byType(NewReminderSheet))
            .chat
            ?.canShare,
        canShare,
      );
      expect(
        find.text(l10n.remindersBothOfUs),
        canShare ? findsOneWidget : findsNothing,
      );
      expect(
        find.text(l10n.remindersOnlyMe),
        canShare ? findsOneWidget : findsNothing,
      );
    });
  }
}
