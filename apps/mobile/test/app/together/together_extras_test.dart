import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/together/chat_campfire_picker.dart';
import 'package:relay/app/together/together_extras.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_message_card.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';
import 'package:relay/features/campfire/presentation/campfire_routes.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_card.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_tile.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_card.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_parts.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_sheet.dart';
import 'package:relay/features/chat/application/conversation_controller.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/domain/message_card.dart';
import 'package:relay/features/chat/presentation/chat_extras.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/presentation/widgets/new_reminder_sheet.dart';
import 'package:relay/features/reminders/presentation/widgets/reminder_card.dart';
import 'package:relay/features/reminders/presentation/widgets/reminders_tile.dart';

import '../../support/campfire_fakes.dart';
import '../../support/chat_fakes.dart';
import '../../support/fireside_fakes.dart';
import '../../support/one_page.dart';
import '../../support/reminder_app.dart';
import '../../support/saved_messages_fake.dart';

/// Its single chats wait for [gate], and can't be read while it [fails].
class _SlowChats extends FakeChatRepository {
  Completer<void>? gate;
  bool fails = false;

  @override
  Stream<ConversationSummary?> watchConversation(String conversationId) async* {
    await gate?.future;
    if (fails) throw const RelayFailure(RelayErrorCode.storage);
    yield* super.watchConversation(conversationId);
  }
}

/// Chats and one chat with the real tiles, cards and sheet in them.
class _Together {
  _Together({this.reminders = true, this.clock, FakeChatRepository? chat})
    : chat = chat ?? FakeChatRepository();

  final bool reminders;
  final DateTime Function()? clock;
  final FakeChatRepository chat;
  final campfire = FakeCampfireRepository();
  final fireside = FakeFiresideRepository();
  final list = FakeRemindersRepository();
  final alerts = FakeReminderAlerts();

  late final GoRouter router = GoRouter(
    initialLocation: '/chat',
    routes: [
      GoRoute(path: '/', builder: (_, _) => const ChatsScreen()),
      GoRoute(
        path: '/chat',
        builder: (_, _) => const ConversationScreen(conversationId: 'c-1'),
      ),
      GoRoute(
        path: '/campfire/:${CampfireRoutes.puzzleParam}',
        name: CampfireRoutes.name,
        builder: (_, state) => Text('PUZZLE ${state.uri.path}'),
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
    final picker = ChatCampfirePicker(repository: chat, games: campfire);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          chatRepositoryProvider.overrideWithValue(chat),
          savedMessagesRepositoryProvider.overrideWithValue(
            FakeSavedMessagesRepository(),
          ),
          ...campfireOverrides(campfire, picker: picker, clock: clock),
          ...firesideOverrides(fireside, includeClock: false),
          ...reminderOverrides(list, alerts: alerts),
          chatExtrasProvider.overrideWithValue(
            TogetherExtras(reminders: reminders),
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

const _puzzle = PuzzleCard(puzzleId: campfireDailyId, seconds: 200, hints: 1);
final _shared = SharedReminderCard(
  reminderId: 'r-1',
  text: 'Buy oat milk',
  dueAt: DateTime(2026, 12, 31, 18),
);

/// The live regions of the page: what a screen reader speaks by itself.
Map<int, String> _liveRegions(WidgetTester tester) {
  final found = <int, String>{};
  void visit(SemanticsNode node) {
    final data = node.getSemanticsData();
    if (data.flagsCollection.isLiveRegion) found[node.id] = data.label;
    node.visitChildren((child) {
      visit(child);
      return true;
    });
  }

  visit(tester.getSemantics(find.byType(MaterialApp)));
  return found;
}

void main() {
  late AppLocalizations l10n;
  setUpAll(
    () async => l10n = await AppLocalizations.delegate.load(const Locale('en')),
  );

  Future<void> openMenu(WidgetTester tester) async {
    await tester.tap(find.byTooltip(l10n.chatAdd));
    await tester.pumpAndSettle();
  }

  testWidgets('Chats shows both tiles and they open their pages', (
    tester,
  ) async {
    final app = _Together();
    await app.pump(tester, location: '/');
    expect(find.byType(CampfireTile), findsOneWidget);
    await tester.tap(find.byType(RemindersTile));
    await tester.pumpAndSettle();
    expect(find.text('REMINDERS'), findsOneWidget);

    app.router.pop();
    await tester.pumpAndSettle();
    await tester.tap(find.byType(CampfireTile));
    await tester.pumpAndSettle();
    expect(find.text('PUZZLE /campfire/$campfireDailyId'), findsOneWidget);
  });

  testWidgets('two quick taps on the reminders tile open one page', (
    tester,
  ) async {
    final app = _Together();
    await app.pump(tester, location: '/');
    await tester.tap(find.byType(RemindersTile));
    await tester.tap(find.byType(RemindersTile));
    await tester.pumpAndSettle();
    expect(find.text('REMINDERS'), findsOneWidget);
    app.router.pop();
    await tester.pumpAndSettle();
    expect(find.text('REMINDERS', skipOffstage: false), findsNothing);
    expect(app.router.canPop(), isFalse);
  });

  testWidgets('a reminder card never shows the name of a deleted account', (
    tester,
  ) async {
    final app = _Together()..show(_shared, mine: true);
    app.chat.conversations = [
      conversation(peerHandle: 'gone-1234', peerDeleted: true),
    ];
    await app.pump(tester);
    expect(find.byType(ReminderCard), findsOneWidget);
    expect(find.textContaining('gone-1234'), findsNothing);
    expect(find.text(l10n.remindersCardForBoth), findsOneWidget);
  });

  testWidgets('without alarms only Campfire is there', (tester) async {
    final app = _Together(reminders: false);
    await app.pump(tester, location: '/');
    expect(find.byType(CampfireTile), findsOneWidget);
    expect(find.byType(RemindersTile), findsNothing);

    app.router.go('/chat');
    await tester.pumpAndSettle();
    await openMenu(tester);
    expect(find.text(l10n.remindersNew), findsNothing);
    expect(find.text(l10n.togetherPlayToday), findsOneWidget);
  });

  testWidgets('without alarms a shared reminder stays a text', (tester) async {
    final app = _Together(reminders: false)..show(_shared);
    await app.pump(tester);
    expect(find.byType(ReminderCard), findsNothing);
    expect(find.text('the text of the message'), findsOneWidget);
    expect(find.byTooltip(l10n.chatAdd), findsOneWidget);
  });

  testWidgets('the tiles fit a small screen with large text', (tester) async {
    await _Together().pump(
      tester,
      location: '/',
      size: const Size(320, 640),
      textScale: 2,
    );
    expect(tester.takeException(), isNull);
    expect(
      tester.getTopLeft(find.byType(RemindersTile)).dy,
      greaterThan(tester.getBottomLeft(find.byType(CampfireTile)).dy),
    );
  });

  testWidgets('a time stays hidden until the puzzle is solved here too', (
    tester,
  ) async {
    final app = _Together()..show(_puzzle);
    await app.pump(tester);
    expect(find.byType(CampfireCard), findsOneWidget);
    expect(find.textContaining('3:20'), findsNothing);

    await tester.tap(find.text(l10n.campfireCardPlay));
    await tester.pumpAndSettle();
    expect(find.text('PUZZLE /campfire/$campfireDailyId'), findsOneWidget);
    app.campfire.games[campfireDailyId] = solvedCampfireGame();
    app.router.pop();
    await tester.pumpAndSettle();
    expect(find.textContaining('3:20'), findsOneWidget);
    expect(find.textContaining('3:42'), findsOneWidget);
  });

  testWidgets('two quick taps on Play open one puzzle', (tester) async {
    final app = _Together()..show(_puzzle);
    await app.pump(tester);
    await expectOnePage(
      tester,
      app.router,
      find.text(l10n.campfireCardPlay),
      '/campfire/$campfireDailyId',
    );
  });

  testWidgets('today\'s solved puzzle is shared from the menu', (tester) async {
    final app = _Together();
    app.campfire.games[campfireDailyId] = solvedCampfireGame();
    await app.pump(tester);
    await openMenu(tester);
    await tester.tap(find.text(l10n.togetherShareToday));
    await tester.pumpAndSettle();
    expect(
      app.chat.messages['c-1']!.map((each) => each.text),
      contains('Campfire $campfireDailyId'),
    );
  });

  for (final (name, contact, deleted) in [
    (
      'blocked',
      const ContactState(blockedByMe: true, endedByMe: false, canBlock: true),
      false,
    ),
    (
      'ended',
      const ContactState(blockedByMe: false, endedByMe: true, canBlock: true),
      false,
    ),
    ('deleted', null, true),
  ]) {
    testWidgets('the menu of a $name chat plays the solved puzzle instead of '
        'sharing it', (tester) async {
      final app = _Together();
      app.chat.conversations = [
        conversation(contact: contact, peerDeleted: deleted),
      ];
      app.campfire.games[campfireDailyId] = solvedCampfireGame();
      await app.pump(tester);
      final actions = const TogetherExtras(reminders: true)
          .actions(tester.element(find.byType(ConversationScreen)), 'c-1');
      final labels = [for (final action in actions) action.label];
      expect(labels, isNot(contains(l10n.togetherShareToday)));
      expect(labels, contains(l10n.togetherPlayToday));

      actions
          .singleWhere((action) => action.label == l10n.togetherPlayToday)
          .onTap();
      await tester.pumpAndSettle();
      expect(find.text('PUZZLE /campfire/$campfireDailyId'), findsOneWidget);
    });
  }

  for (final failed in [false, true]) {
    final when = failed ? 'could not be read' : 'is being read';

    void arrive(WidgetTester tester, _SlowChats chat) {
      chat
        ..fails = false
        ..gate?.complete();
      if (!failed) return;
      ProviderScope.containerOf(tester.element(find.byType(ConversationScreen)))
          .invalidate(conversationSummaryProvider('c-1'));
    }

    _SlowChats slow() => _SlowChats()
      ..fails = failed
      ..gate = failed ? null : Completer<void>();

    testWidgets('a reminder names nobody while the chat $when', (tester) async {
      final semantics = tester.ensureSemantics();
      final chat = slow();
      final app = _Together(chat: chat)..show(_shared);
      await app.pump(tester);
      String spoken() => tester.getSemantics(find.text('Buy oat milk')).label;
      expect(spoken(), startsWith('Reminder\n'));

      arrive(tester, chat);
      await tester.pumpAndSettle();
      expect(spoken(), startsWith('Reminder from @alice\n'));
      semantics.dispose();
    });

    for (final deleted in [false, true]) {
      testWidgets('a puzzle card calls nobody deleted while the chat $when, '
          'then names ${deleted ? 'a deleted' : 'the'} person', (tester) async {
        final chat = slow()
          ..conversations = [conversation(peerDeleted: deleted)];
        final app = _Together(chat: chat)..show(_puzzle);
        await app.pump(tester);
        Finder solvedBy(String name) =>
            find.text(l10n.campfireCardTheirs(name));
        expect(solvedBy('The other person'), findsOneWidget);
        expect(find.textContaining(l10n.deletedUser), findsNothing);

        arrive(tester, chat);
        await tester.pumpAndSettle();
        expect(solvedBy(deleted ? l10n.deletedUser : '@alice'), findsOneWidget);
      });
    }

    for (final ended in [false, true]) {
      testWidgets('the menu shares nothing while the chat $when, then '
          '${ended ? 'plays' : 'shares'}', (tester) async {
        final chat = slow()
          ..conversations = [
            conversation(
              contact: ContactState(
                blockedByMe: false,
                endedByMe: ended,
                canBlock: true,
              ),
            ),
          ];
        final app = _Together(chat: chat);
        app.campfire.games[campfireDailyId] = solvedCampfireGame();
        await app.pump(tester);
        List<String> labels() => [
          for (final action in const TogetherExtras(
            reminders: true,
          ).actions(tester.element(find.byType(ConversationScreen)), 'c-1'))
            action.label,
        ];
        expect(labels(), contains(l10n.togetherPlayToday));
        expect(labels(), isNot(contains(l10n.togetherShareToday)));

        arrive(tester, chat);
        await tester.pumpAndSettle();
        await openMenu(tester);
        expect(
          find.text(ended ? l10n.togetherPlayToday : l10n.togetherShareToday),
          findsOneWidget,
        );
        expect(
          find.text(ended ? l10n.togetherShareToday : l10n.togetherPlayToday),
          findsNothing,
        );
      });
    }
  }

  for (final solved in [false, true]) {
    testWidgets('an open menu opens the new puzzle after midnight '
        'when ${solved ? 'share' : 'play'} was offered', (tester) async {
      var now = campfireDay;
      final app = _Together(clock: () => now);
      app.chat.setMessages('c-1', []);
      if (solved) app.campfire.games[campfireDailyId] = solvedCampfireGame();
      await app.pump(tester);
      await openMenu(tester);
      now = DateTime(2027);
      await tester.tap(
        find.text(solved ? l10n.togetherShareToday : l10n.togetherPlayToday),
      );
      await tester.pumpAndSettle();
      expect(find.text('PUZZLE /campfire/d-2027-01-01'), findsOneWidget);
      expect(app.chat.messages['c-1'] ?? [], isEmpty);
    });
  }

  testWidgets('the menu follows the day while the chat is open', (
    tester,
  ) async {
    var now = campfireDay;
    final app = _Together(clock: () => now);
    app.campfire.games[campfireDailyId] = solvedCampfireGame();
    app.campfire.games['d-2027-01-01'] = solvedCampfireGame(
      puzzleId: 'd-2027-01-01',
    );
    await app.pump(tester);
    now = DateTime(2027);
    await tester.pump(const Duration(minutes: 1));
    await tester.pumpAndSettle();
    await openMenu(tester);
    await tester.tap(find.text(l10n.togetherShareToday));
    await tester.pumpAndSettle();
    expect(
      app.chat.messages['c-1']!.map((each) => each.text),
      contains('Campfire d-2027-01-01'),
    );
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

  test('blocked, ended and deleted chats are not offered', () async {
    ContactState contact({bool blocked = false, bool ended = false}) =>
        ContactState(blockedByMe: blocked, endedByMe: ended, canBlock: true);
    final chat = FakeChatRepository()
      ..conversations = [
        conversation(),
        conversation(id: 'c-2', peerDeleted: true),
        conversation(id: 'c-3', contact: contact(blocked: true)),
        conversation(id: 'c-4', contact: contact(ended: true)),
        conversation(id: 'c-5', peerHandle: 'bob', contact: contact()),
      ];
    final picker = ChatCampfirePicker(
      repository: chat,
      games: FakeCampfireRepository(),
    );
    expect(await picker.chats(), [
      (id: 'c-1', name: '@alice'),
      (id: 'c-5', name: '@bob'),
    ]);
    chat.failures['send'] = const RelayFailure(RelayErrorCode.internal);
    await expectLater(
      picker.share('c-1', campfireDailyId),
      throwsA(isA<RelayFailure>()),
    );
  });

  for (final reminders in [true, false]) {
    testWidgets('fireside works in menu and chat with reminders=$reminders', (
      tester,
    ) async {
      final app = _Together(reminders: reminders);
      await app.pump(tester);
      await openMenu(tester);
      expect(find.text(l10n.firesideTitle), findsOneWidget);
      await tester.tap(find.text(l10n.firesideTitle));
      await tester.pumpAndSettle();

      expect(find.byType(FiresideSheet), findsOneWidget);
      expect(find.text('Mountains or sea?'), findsOneWidget);
      await tester.tap(find.text('Sea'));
      await tester.pumpAndSettle();
      expect(find.byType(FiresideSheet), findsNothing);
      expect(app.fireside.answerCalls, hasLength(1));

      // PickCard shows on phones with and without alarms.
      app.show(
        const PickCard(day: firesideTodayId, choice: PickChoice.second),
        mine: true,
      );
      await tester.pumpAndSettle();
      expect(find.byType(FiresideCard), findsOneWidget);
      expect(find.text('You chose sea.'), findsOneWidget);
    });
  }

  testWidgets('a new message in the chat completes the fireside pair', (
    tester,
  ) async {
    final app = _Together();
    app.fireside.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
      mine: FiresidePick.first,
    );
    app.show(
      const PickCard(day: firesideTodayId, choice: PickChoice.first),
      mine: true,
    );
    await app.pump(tester);
    expect(find.text('You chose mountains.'), findsOneWidget);

    // Peer sends their answer without notifying FiresideRepository directly:
    // watchChat hears the new message and refreshes the card.
    app.fireside.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
      mine: FiresidePick.first,
      theirs: FiresidePick.first,
    );
    app.chat.setMessages('c-1', [
      message(
        id: 'm-2',
        mine: false,
        sequence: 2,
        card: const PickCard(day: firesideTodayId, choice: PickChoice.first),
      ),
      ...app.chat.messages['c-1']!,
    ]);
    await tester.pumpAndSettle();

    expect(find.byType(FiresideCard), findsNWidgets(2));
    expect(find.byType(FiresideComparison), findsOneWidget);
    expect(find.text('You chose mountains.'), findsOneWidget);
    expect(find.text('You both chose mountains!'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(FiresideCard),
        matching: find.text('@alice'),
      ),
      findsOneWidget,
    );
  });

  testWidgets(
    'a chat with both cards shows one comparison when the peer answered first',
    (tester) async {
      final app = _Together();
      app.fireside.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
        theirs: FiresidePick.first,
      );
      app.show(
        const PickCard(day: firesideTodayId, choice: PickChoice.first),
        mine: false,
      );
      await app.pump(tester);
      expect(find.text('@alice answered. And you?'), findsOneWidget);

      await tester.tap(find.text('Sea'));
      app.chat.setMessages('c-1', [
        message(
          id: 'm-2',
          mine: true,
          sequence: 2,
          card: const PickCard(day: firesideTodayId, choice: PickChoice.second),
        ),
        ...app.chat.messages['c-1']!,
      ]);
      await tester.pumpAndSettle();

      expect(find.byType(FiresideCard), findsNWidgets(2));
      expect(find.byType(FiresideComparison), findsOneWidget);
      expect(find.text('You chose sea.'), findsOneWidget);
      expect(
        find.descendant(
          of: find.byType(FiresideCard),
          matching: find.text('@alice'),
        ),
        findsOneWidget,
      );
    },
  );

  testWidgets(
    'blocked, ended and deleted chats disable fireside card buttons',
    (tester) async {
      for (final summary in [
        conversation(
          contact: const ContactState(
            blockedByMe: true,
            endedByMe: false,
            canBlock: true,
          ),
        ),
        conversation(
          contact: const ContactState(
            blockedByMe: false,
            endedByMe: true,
            canBlock: true,
          ),
        ),
        conversation(peerDeleted: true),
      ]) {
        final app = _Together();
        app.chat.conversations = [summary];
        app.fireside.setAnswers(
          'c-1',
          firesideTodayId,
          theirs: FiresidePick.second,
        );
        app.show(
          const PickCard(day: firesideTodayId, choice: PickChoice.second),
          mine: false,
        );
        await app.pump(tester, location: '/chat');
        expect(find.text(l10n.firesideCannotAnswer), findsOneWidget);
        expect(find.text('Mountains'), findsNothing);
        expect(find.text('Sea'), findsNothing);
        await tester.pumpWidget(const SizedBox());
      }
    },
  );

  testWidgets(
    'received fireside card hides Copy text until answered, then offers it',
    (tester) async {
      final handle = tester.ensureSemantics();
      final copied = <String>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData') {
            copied.add((call.arguments as Map)['text'] as String);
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

      bool hasLongPressAction() => tester
          .getSemantics(find.bySemanticsLabel(RegExp(r'(?:^|\n)@alice, ')))
          .getSemanticsData()
          .hasAction(SemanticsAction.longPress);

      // 1. Read failure: no Copy text, no menu, no long-press semantics action.
      final app = _Together();
      app.fireside.answersFailure = const RelayFailure(RelayErrorCode.network);
      app.show(
        const PickCard(day: firesideTodayId, choice: PickChoice.second),
        mine: false,
      );
      await app.pump(tester);
      expect(hasLongPressAction(), isFalse);
      await tester.longPress(find.byType(RelayMessageCard));
      await tester.pumpAndSettle();
      expect(find.text(l10n.actionCopyText), findsNothing);
      expect(find.byType(RelaySheetBody), findsNothing);

      // 2. Loaded but unanswered: still no Copy text, no menu, no semantics action.
      app.fireside
        ..answersFailure = null
        ..stored[('c-1', firesideTodayId)] = const FiresideAnswers(
          theirs: FiresidePick.second,
        );
      await tester.tap(find.text(l10n.actionRetry));
      await tester.pumpAndSettle();
      expect(hasLongPressAction(), isFalse);
      await tester.longPress(find.byType(RelayMessageCard));
      await tester.pumpAndSettle();
      expect(find.text(l10n.actionCopyText), findsNothing);
      expect(find.byType(RelaySheetBody), findsNothing);

      // 3. After answering: long-press action and Copy text appear.
      await tester.tap(find.text('Mountains'));
      await tester.pumpAndSettle();
      expect(hasLongPressAction(), isTrue);
      await tester.longPress(find.byType(RelayMessageCard));
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.actionCopyText));
      await tester.pumpAndSettle();
      expect(copied, ['the text of the message']);
      handle.dispose();
    },
  );

  group('the result of the fireside question is read out once', () {
    Future<_Together> chatWithCard(WidgetTester tester) async {
      final app = _Together()
        ..show(const PickCard(day: firesideTodayId, choice: PickChoice.second));
      app.fireside.setAnswers(
        'c-1',
        firesideTodayId,
        theirs: FiresidePick.second,
      );
      await app.pump(tester);
      expect(find.byType(FiresideCard), findsOneWidget);
      return app;
    }

    Future<void> openSheet(WidgetTester tester) async {
      await openMenu(tester);
      await tester.tap(find.text(l10n.firesideTitle).last);
      await tester.pumpAndSettle();
      expect(find.byType(FiresideSheet), findsOneWidget);
    }

    Future<void> closeSheet(WidgetTester tester) async {
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(FiresideSheet), findsNothing);
      expect(find.byType(FiresideComparison), findsOneWidget);
    }

    void answerElsewhere(_Together app) => app.fireside.setAnswers(
      'c-1',
      firesideTodayId,
      mine: FiresidePick.first,
      theirs: FiresidePick.second,
    );

    testWidgets('by the sheet, then not by the card', (tester) async {
      final handle = tester.ensureSemantics();
      final app = await chatWithCard(tester);
      await openSheet(tester);
      expect(_liveRegions(tester), isEmpty);
      answerElsewhere(app);
      await tester.pumpAndSettle();
      expect(_liveRegions(tester), hasLength(1));

      await closeSheet(tester);
      expect(_liveRegions(tester), isEmpty);
      handle.dispose();
    });

    for (final inSheet in [true, false]) {
      testWidgets('by the ${inSheet ? 'sheet' : 'card'} when the sheet knew '
          'only my answer at first', (tester) async {
        final handle = tester.ensureSemantics();
        final app = await chatWithCard(tester);
        app.fireside.setAnswers('c-1', firesideTodayId);
        await tester.pumpAndSettle();
        await openSheet(tester);
        app.fireside.setAnswers(
          'c-1',
          firesideTodayId,
          mine: FiresidePick.first,
        );
        await tester.pumpAndSettle();
        expect(_liveRegions(tester).values, ['You chose mountains.']);

        if (inSheet) {
          answerElsewhere(app);
          await tester.pumpAndSettle();
          expect(_liveRegions(tester).values.single, contains('Sea'));
        }
        await closeSheet(tester);
        expect(_liveRegions(tester), hasLength(inSheet ? 0 : 1));
        handle.dispose();
      });
    }

    testWidgets('by the card, then not by the sheet', (tester) async {
      final handle = tester.ensureSemantics();
      final app = await chatWithCard(tester);
      answerElsewhere(app);
      await tester.pumpAndSettle();
      expect(_liveRegions(tester), hasLength(1));

      await openSheet(tester);
      expect(_liveRegions(tester), isEmpty);
      await closeSheet(tester);
      expect(_liveRegions(tester), isEmpty);
      handle.dispose();
    });

    testWidgets('by the card after an answer in the sheet', (tester) async {
      final handle = tester.ensureSemantics();
      final app = await chatWithCard(tester);
      await openSheet(tester);
      final gate = app.fireside.answerGate = Completer<void>();
      await tester.tap(
        find.descendant(
          of: find.byType(FiresideSheet),
          matching: find.text('Mountains'),
        ),
      );
      await tester.pump();
      // The chat hears of the answer before the sheet does.
      answerElsewhere(app);
      await tester.pump();
      await tester.pump();
      expect(_liveRegions(tester), isEmpty);
      app.fireside.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
        theirs: FiresidePick.second,
      );
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.byType(FiresideSheet), findsNothing);
      expect(_liveRegions(tester), hasLength(1));
      handle.dispose();
    });
  });

  group('with a screen reader an answer in the sheet is read out once', () {
    Future<_Together> answer(
      WidgetTester tester, {
      required List<ChatMessage> messages,
      FiresidePick? theirs,
      void Function(_Together app)? beforeTap,
    }) async {
      tester.platformDispatcher.accessibilityFeaturesTestValue =
          const FakeAccessibilityFeatures(accessibleNavigation: true);
      addTearDown(
        tester.platformDispatcher.clearAccessibilityFeaturesTestValue,
      );
      final app = _Together();
      app.chat.setMessages('c-1', messages);
      app.fireside.setAnswers('c-1', firesideTodayId, theirs: theirs);
      await app.pump(tester);
      await openMenu(tester);
      await tester.tap(find.text(l10n.firesideTitle).last);
      await tester.pumpAndSettle();
      beforeTap?.call(app);
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byType(FiresideSheet),
          matching: find.text('Mountains'),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(FiresideSheet), findsNothing);
      return app;
    }

    ChatMessage theirCard({required int sequence}) => message(
      id: 'm-theirs',
      mine: false,
      sequence: sequence,
      card: const PickCard(day: firesideTodayId, choice: PickChoice.second),
    );

    /// Nothing is left, or added, after the snackbar has gone.
    Future<void> expectSilence(WidgetTester tester) async {
      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
      expect(_liveRegions(tester), isEmpty);
    }

    testWidgets('when I answer first', (tester) async {
      final handle = tester.ensureSemantics();
      final app = await answer(tester, messages: []);
      expect(_liveRegions(tester).values, ['You chose mountains.']);
      app.show(
        const PickCard(day: firesideTodayId, choice: PickChoice.first),
        mine: true,
      );
      await tester.pumpAndSettle();
      expect(_liveRegions(tester), hasLength(1));
      await expectSilence(tester);
      handle.dispose();
    });

    testWidgets('and their answer that is read later by the card', (
      tester,
    ) async {
      final handle = tester.ensureSemantics();
      final gate = Completer<void>();
      final app = await answer(
        tester,
        messages: [],
        beforeTap: (app) {
          // Their card is in the chat, but the answers are still being read.
          app.fireside.answersGate = gate;
          app.fireside.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
            theirs: FiresidePick.second,
          );
          app.chat.setMessages('c-1', [theirCard(sequence: 1)]);
        },
      );
      expect(_liveRegions(tester).values, ['You chose mountains.']);
      expect(find.byType(FiresideComparison), findsNothing);

      app.fireside.answersGate = null;
      gate.complete();
      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
      expect(find.byType(FiresideComparison), findsOneWidget);
      final spoken = _liveRegions(tester);
      expect(spoken, hasLength(1));
      expect(spoken.values.single, contains('Sea'));
      handle.dispose();
    });

    testWidgets('when their card is far up in the list', (tester) async {
      final handle = tester.ensureSemantics();
      await answer(
        tester,
        theirs: FiresidePick.second,
        messages: [
          for (var i = 0; i < 30; i++)
            message(id: 'm-$i', sequence: i + 2, text: 'filler message $i'),
          theirCard(sequence: 1),
        ],
      );
      expect(find.byType(FiresideCard), findsNothing);
      expect(_liveRegions(tester).values, ['You chose mountains. @alice: Sea']);
      await expectSilence(tester);

      await tester.drag(find.byType(ListView), const Offset(0, 3000));
      await tester.pumpAndSettle();
      expect(find.byType(FiresideComparison), findsOneWidget);
      expect(_liveRegions(tester), isEmpty);
      handle.dispose();
    });

    testWidgets('when their card is in sight', (tester) async {
      final handle = tester.ensureSemantics();
      await answer(
        tester,
        theirs: FiresidePick.first,
        messages: [theirCard(sequence: 1)],
      );
      expect(find.byType(FiresideComparison), findsOneWidget);
      expect(_liveRegions(tester).values, ['You both chose mountains!']);
      await expectSilence(tester);
      handle.dispose();
    });
  });

  testWidgets(
    'fireside result is announced once on answer and not on open or scroll',
    (tester) async {
      final handle = tester.ensureSemantics();
      final app = _Together();
      app.fireside.setAnswers(
        'c-1',
        '2026-12-30',
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      );
      app.chat.setMessages('c-1', [
        for (var i = 0; i < 30; i++)
          message(id: 'm-$i', sequence: i + 2, text: 'filler message $i'),
        message(
          id: 'm-old-pick',
          mine: false,
          sequence: 1,
          card: const PickCard(day: '2026-12-30', choice: PickChoice.second),
        ),
      ]);
      await app.pump(tester);
      expect(_liveRegions(tester), isEmpty);

      // Scroll up to the old answered card and back down: no live region.
      final list = find.byType(ListView);
      await tester.drag(list, const Offset(0, 3000));
      await tester.pumpAndSettle();
      expect(find.byType(FiresideCard), findsOneWidget);
      expect(_liveRegions(tester), isEmpty);

      await tester.drag(list, const Offset(0, -3000));
      await tester.pumpAndSettle();
      expect(_liveRegions(tester), isEmpty);
      handle.dispose();
    },
  );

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
      const TogetherExtras(reminders: true).remindMe(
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

  testWidgets('the first reminder from a message that the keyboard pushed out '
      'of sight asks for the alerts', (tester) async {
    final app = _Together()..alerts.current = ReminderPermission.ask;
    app.chat.setMessages('c-1', [
      for (var i = 0; i < 30; i += 1)
        message(id: 'm-$i', text: 'Message $i', sequence: 100 - i),
    ]);
    await app.pump(tester);
    final shown = [
      for (var i = 0; i < 30; i += 1)
        if (find.text('Message $i').hitTestable().evaluate().isNotEmpty) i,
    ];
    final top = find.text('Message ${shown.last}', skipOffstage: false);
    await tester.longPress(top);
    await tester.pumpAndSettle();
    await tapReminderText(tester, l10n.chatRemindMe);
    final field = find.descendant(
      of: find.byType(NewReminderSheet),
      matching: find.byType(TextField),
    );
    await tester.tap(field);
    tester.view.viewInsets = const FakeViewPadding(bottom: 400);
    await tester.pumpAndSettle();
    await tester.enterText(field, 'Answer this');
    expect(top, findsNothing, reason: 'the list let go of it');
    tester.view.viewInsets = FakeViewPadding.zero;
    await tester.pumpAndSettle();
    await tapReminderText(tester, 'In 1 hour');
    await tapReminderText(tester, l10n.remindersActionSet);
    expect(find.text(l10n.remindersAlertsTitle), findsOneWidget);
    await tapReminderText(tester, l10n.remindersAlertsContinue);
    expect(app.alerts.asked, 1);
    expect(find.textContaining('Reminder set: Today'), findsOneWidget);
  });
}
