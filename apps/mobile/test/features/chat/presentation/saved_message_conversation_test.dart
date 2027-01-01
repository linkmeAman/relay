import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/page_stack_observer.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/domain/message_card.dart';
import 'package:relay/features/chat/domain/saved_message.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/pump.dart';
import '../../../support/saved_messages_fake.dart';

Future<void> pumpConversation(
  WidgetTester tester,
  FakeChatRepository chat,
  FakeSavedMessagesRepository saved, {
  bool available = true,
  String? messageId,
  bool reducedMotion = false,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      Builder(
        builder: (context) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(disableAnimations: reducedMotion),
          child: ConversationScreen(
            conversationId: 'c-1',
            messageId: messageId,
          ),
        ),
      ),
      overrides: [
        chatRepositoryProvider.overrideWithValue(chat),
        savedMessagesAvailableProvider.overrideWithValue(available),
        savedMessagesRepositoryProvider.overrideWithValue(saved),
      ],
    ),
  );
  await tester.pumpAndSettle();
}

class _PagingChat extends FakeChatRepository {
  _PagingChat(this.all) {
    messages = {'c-1': all.take(50).toList()};
  }

  final List<ChatMessage> all;
  final cursors = <int?>[];
  bool fail = false;

  @override
  Future<void> loadOlder(String conversationId, {int? beforeSequence}) async {
    cursors.add(beforeSequence);
    await super.loadOlder(conversationId, beforeSequence: beforeSequence);
    if (fail) throw StateError('history unavailable');
    final through = (beforeSequence ?? 1) - 50;
    setMessages(conversationId, [
      for (final item in all)
        if (item.sequence! >= through) item,
    ]);
  }
}

void main() {
  testWidgets('a saved-message jump finishes when a message arrives', (
    tester,
  ) async {
    final history = [
      for (var i = 80; i >= 1; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    final chat = FakeChatRepository()
      ..messages = {'c-1': history.take(40).toList()};
    final saved = FakeSavedMessagesRepository()
      ..history['m-10'] = MessageWindow(history)
      ..historyGate = Completer<void>();
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'm-10');
    chat.setMessages('c-1', [
      message(id: 'm-81', text: 'Message 81', sequence: 81),
      ...history.take(40),
    ]);
    await tester.idle();
    await tester.pump();
    expect(find.byKey(const ValueKey('saved-message-highlight')), findsNothing);
    saved.historyGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('Message 10').hitTestable(), findsOneWidget);
    expect(
      find.byKey(const ValueKey('saved-message-highlight')),
      findsOneWidget,
    );
  });

  testWidgets('pages older than the opened window without moving the list', (
    tester,
  ) async {
    final all = [
      for (var i = 300; i >= 1; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    final chat = _PagingChat(all);
    final saved = FakeSavedMessagesRepository()
      ..history['m-150'] = MessageWindow(all.take(171).toList());
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'm-150');

    final scroll = tester
        .widget<ListView>(find.byType(ListView).first)
        .controller!;
    chat.loadOlderGate = Completer<void>();
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pump();
    expect(chat.cursors, [130]);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    scroll.jumpTo(scroll.position.maxScrollExtent - 20);
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pump();
    expect(chat.cursors, [130]);
    // Measure after the two jumps, which are scrolling of the test itself.
    final before = tester.getCenter(find.text('Message 130')).dy;
    // The window is read again some frames after the load has ended.
    final historyGate = saved.historyGate = Completer<void>();
    chat.loadOlderGate!.complete();
    chat.loadOlderGate = null;
    await tester.pump();
    await tester.pump();
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(tester.getCenter(find.text('Message 130')).dy, closeTo(before, 2));
    saved.historyGate = null;
    historyGate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Message 129'), findsWidgets);
    expect(tester.getCenter(find.text('Message 130')).dy, closeTo(before, 2));

    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(chat.cursors.take(2), [130, 80]);
    expect(find.text('Message 80'), findsWidgets);
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(chat.cursors.take(3), [130, 80, 30]);
    expect(find.text('Message 30'), findsWidgets);
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(find.text('Message 1'), findsOneWidget);
  });

  testWidgets('a failed opened-history load retries on the next scroll', (
    tester,
  ) async {
    final all = [
      for (var i = 300; i >= 1; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    final chat = _PagingChat(all)..fail = true;
    final saved = FakeSavedMessagesRepository()
      ..history['m-150'] = MessageWindow(all.take(171).toList());
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'm-150');
    final scroll = tester
        .widget<ListView>(find.byType(ListView).first)
        .controller!;
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(chat.cursors, [130]);
    expect(find.text('Message 130'), findsOneWidget);
    chat.fail = false;
    scroll.jumpTo(scroll.position.maxScrollExtent - 20);
    await tester.pumpAndSettle();
    expect(chat.cursors.take(2), [130, 130]);
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pumpAndSettle();
    expect(find.text('Message 80'), findsWidgets);
  });

  for (final (label, status, sequence, card, isSaved, offered) in [
    ('sent', ChatMessageStatus.sent, 1, false, false, true),
    ('pending', ChatMessageStatus.pending, null, false, false, false),
    ('failed', ChatMessageStatus.failed, null, false, false, false),
    ('card', ChatMessageStatus.sent, 1, true, false, false),
    ('saved', ChatMessageStatus.sent, 1, false, true, true),
  ]) {
    testWidgets('save menu for $label', (tester) async {
      final saved = FakeSavedMessagesRepository();
      addTearDown(saved.changes.close);
      final chat = FakeChatRepository()
        ..messages = {
          'c-1': [
            message(
              text: 'A message',
              status: status,
              sequence: sequence,
              saved: isSaved,
              card: card
                  ? const ReminderFinishedCard(
                      reminderId: 'r',
                      text: 'A message',
                    )
                  : null,
            ),
          ],
        };
      await pumpConversation(tester, chat, saved);
      await tester.longPress(find.text('A message'));
      await tester.pumpAndSettle();
      final action = find.text(isSaved ? 'Remove from saved' : 'Save');
      expect(action, offered ? findsOneWidget : findsNothing);
      if (offered && !isSaved) {
        expect(find.text('Only you see it'), findsOneWidget);
        await tester.tap(action);
        await tester.pump();
        expect(saved.saveCalls, 1);
        expect(find.text('Saved'), findsOneWidget);
      } else if (isSaved) {
        await tester.tap(action);
        await tester.pump();
        expect(saved.unsaveCalls, 1);
      }
    });
  }

  testWidgets('disabled feature hides a saved bookmark and its semantics', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final chat = FakeChatRepository()
      ..messages = {
        'c-1': [message(text: 'Saved text', sequence: 1, saved: true)],
      };
    final saved = FakeSavedMessagesRepository();
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, available: false);
    expect(find.byIcon(Icons.bookmark_rounded), findsNothing);
    expect(find.bySemanticsLabel(RegExp('Saved message')), findsNothing);
    semantics.dispose();
  });

  for (final parkTarget in [true, false]) {
    testWidgets(
      'a delayed history read cannot show a newly parked ${parkTarget ? 'target' : 'other message'}',
      (tester) async {
        final original = [
          message(id: 'new', text: 'Newest', sequence: 3),
          message(id: 'other', text: 'Other private text', sequence: 2),
          message(id: 'old', text: 'Target private text', sequence: 1),
        ];
        final chat = FakeChatRepository()
          ..messages = {
            'c-1': [original.first],
          };
        final saved = FakeSavedMessagesRepository()
          ..history['old'] = MessageWindow(original)
          ..historyGate = Completer<void>();
        addTearDown(saved.changes.close);
        await pumpConversation(tester, chat, saved, messageId: 'old');
        final readsBeforeParking = saved.historyCalls;
        expect(readsBeforeParking, greaterThan(0));
        final parked = message(
          id: parkTarget ? 'old' : 'other',
          text: parkTarget ? 'Target private text' : 'Other private text',
          sequence: parkTarget ? 1 : 2,
          parked: true,
        );
        chat.setMessages('c-1', [original.first, parked]);
        await tester.pump();
        await tester.pump();
        expect(saved.historyCalls, greaterThan(readsBeforeParking));
        saved.historyGate!.complete();
        await tester.pumpAndSettle();
        expect(
          find.text(parkTarget ? 'Target private text' : 'Other private text'),
          findsNothing,
        );
        if (!parkTarget) {
          expect(find.text('Target private text'), findsOneWidget);
        }
      },
    );
  }

  for (final parkTarget in [true, false]) {
    testWidgets(
      'history parking precedes the chat update for ${parkTarget ? 'the target' : 'another message'}',
      (tester) async {
        final original = [
          message(id: 'new', text: 'Newest', sequence: 3),
          message(id: 'other', text: 'Other private text', sequence: 2),
          message(id: 'old', text: 'Target private text', sequence: 1),
        ];
        final chat = FakeChatRepository()..messages = {'c-1': original};
        final saved = FakeSavedMessagesRepository()
          ..history['old'] = MessageWindow(original);
        addTearDown(saved.changes.close);
        await pumpConversation(tester, chat, saved, messageId: 'old');

        final index = parkTarget ? 2 : 1;
        final text = original[index].text!;
        final parked = [...original]
          ..[index] = message(
            id: original[index].id,
            text: text,
            sequence: original[index].sequence,
            parked: true,
          );
        saved.history['old'] = MessageWindow(parked);
        saved.changes.add(null);
        await tester.pumpAndSettle();
        expect(find.text(text), findsNothing);

        chat.setMessages('c-1', parked);
        await tester.pumpAndSettle();
        expect(find.text(text), findsNothing);

        chat.setMessages('c-1', original);
        await tester.pumpAndSettle();
        expect(find.text(text), findsNothing);
        saved.history['old'] = MessageWindow(original);
        saved.changes.add(null);
        await tester.pumpAndSettle();
        expect(find.text(text), findsOneWidget);
      },
    );
  }

  testWidgets('taking the list keeps a delayed displayed-window refresh', (
    tester,
  ) async {
    final messages = [
      for (var i = 500; i >= 1; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    final chat = FakeChatRepository()
      ..messages = {'c-1': messages.take(10).toList()};
    final saved = FakeSavedMessagesRepository()
      ..history['m-1'] = MessageWindow(messages);
    addTearDown(saved.changes.close);
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', messageId: 'm-1'),
        overrides: [
          chatRepositoryProvider.overrideWithValue(chat),
          savedMessagesAvailableProvider.overrideWithValue(true),
          savedMessagesRepositoryProvider.overrideWithValue(saved),
        ],
      ),
    );
    await tester.pump();
    final list = find.byType(ListView).first;
    for (var i = 0; i < 10; i++) {
      if ((tester.widget<ListView>(list).childrenDelegate.estimatedChildCount ??
              0) >
          400) {
        break;
      }
      await tester.pump();
    }
    final position = tester
        .state<ScrollableState>(
          find.descendant(of: list, matching: find.byType(Scrollable)).first,
        )
        .position;
    expect(saved.historyCalls, greaterThan(0));
    expect(
      tester.widget<ListView>(list).childrenDelegate.estimatedChildCount,
      greaterThan(400),
    );
    expect(position.maxScrollExtent, greaterThan(position.pixels));
    expect(find.text('Message 1'), findsNothing);
    final visible = messages.firstWhere(
      (item) => find.text(item.text!).hitTestable().evaluate().isNotEmpty,
    );
    saved.historyGate = Completer<void>();
    saved.history['m-1'] = MessageWindow([
      for (final item in messages)
        if (item.id == visible.id)
          message(
            id: item.id,
            text: item.text,
            sequence: item.sequence,
            parked: true,
          )
        else
          item,
    ]);
    saved.changes.add(null);
    final gesture = await tester.startGesture(tester.getCenter(list));
    await tester.pump();
    final before = position.pixels;
    saved.historyGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text(visible.text!), findsNothing);
    expect(position.pixels, closeTo(before, 0.1));
    await gesture.up();
  });

  testWidgets('taking the list cancels a delayed open', (tester) async {
    final messages = [
      for (var i = 60; i >= 1; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    final chat = FakeChatRepository()
      ..messages = {'c-1': messages.take(20).toList()};
    final saved = FakeSavedMessagesRepository()
      ..history['m-5'] = MessageWindow(messages)
      ..historyGate = Completer<void>();
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'm-5');
    await tester.drag(find.byType(ListView).first, const Offset(0, 200));
    await tester.pump();
    saved.historyGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('Message 5'), findsNothing);
    expect(find.byKey(const ValueKey('saved-message-highlight')), findsNothing);
  });

  testWidgets('an old reading place survives a covered chat refresh', (
    tester,
  ) async {
    final messages = [
      for (var i = 60; i >= 1; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    final chat = FakeChatRepository()
      ..messages = {'c-1': messages.take(10).toList()};
    final saved = FakeSavedMessagesRepository()
      ..history['m-5'] = MessageWindow(messages);
    addTearDown(saved.changes.close);
    final pages = PageStackObserver();
    final navigator = GlobalKey<NavigatorState>();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          chatRepositoryProvider.overrideWithValue(chat),
          savedMessagesAvailableProvider.overrideWithValue(true),
          savedMessagesRepositoryProvider.overrideWithValue(saved),
        ],
        child: MaterialApp(
          navigatorKey: navigator,
          navigatorObservers: [pages],
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: ConversationScreen(
            conversationId: 'c-1',
            messageId: 'm-5',
            pages: pages,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final before = tester.getCenter(find.text('Message 5')).dy;
    navigator.currentState!.push(
      MaterialPageRoute<void>(
        builder: (_) => const Scaffold(body: Text('Cover')),
      ),
    );
    await tester.pumpAndSettle();
    final added = [
      for (var i = 70; i > 60; i--)
        message(id: 'm-$i', text: 'Message $i', sequence: i),
    ];
    saved.historyGate = Completer<void>();
    saved.history['m-5'] = MessageWindow([...added, ...messages]);
    chat.setMessages('c-1', [...added, ...messages.take(10)]);
    await tester.pump();
    await tester.pump();
    saved.historyGate!.complete();
    await tester.pumpAndSettle();
    navigator.currentState!.pop();
    await tester.pumpAndSettle();
    expect(find.text('Message 5'), findsOneWidget);
    expect(tester.getCenter(find.text('Message 5')).dy, closeTo(before, 2));
  });

  testWidgets('save entry is hidden until available and full is explained', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..saveResult = SaveMessageResult.full;
    addTearDown(saved.changes.close);
    final chat = FakeChatRepository()
      ..messages = {
        'c-1': [message(text: 'Confirmed', sequence: 1)],
      };
    await pumpConversation(tester, chat, saved, available: false);
    await tester.longPress(find.text('Confirmed'));
    await tester.pumpAndSettle();
    expect(find.text('Save'), findsNothing);
    expect(find.text('Copy text'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Copy text'), findsNothing);
    await pumpConversation(tester, chat, saved);
    await tester.longPress(find.text('Confirmed'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save'));
    await tester.pump();
    expect(
      find.text('You have 500 saved messages. Remove some to save more.'),
      findsOneWidget,
    );
  });

  testWidgets(
    'opens an old message with reduced motion and retains newer messages',
    (tester) async {
      final messages = [
        for (var i = 60; i >= 1; i--)
          message(id: 'm-$i', text: 'Message $i', sequence: i),
      ];
      final chat = FakeChatRepository()
        ..messages = {'c-1': messages.take(10).toList()};
      final saved = FakeSavedMessagesRepository()
        ..history['m-5'] = MessageWindow(messages);
      addTearDown(saved.changes.close);
      await pumpConversation(
        tester,
        chat,
        saved,
        messageId: 'm-5',
        reducedMotion: true,
      );
      expect(find.text('Message 5'), findsOneWidget);
      expect(
        find.byKey(const ValueKey('saved-message-highlight')),
        findsOneWidget,
      );
      expect(
        tester
            .widget<TweenAnimationBuilder<double>>(
              find.byKey(const ValueKey('saved-message-highlight')),
            )
            .duration,
        Duration.zero,
      );
      expect(
        tester.getCenter(find.text('Message 5')).dy,
        inInclusiveRange(0, 600),
      );
      expect(find.byType(RelayMessageBubble), findsWidgets);
    },
  );

  testWidgets('opening a message fades in its highlight', (tester) async {
    final messages = [message(text: 'Target', sequence: 1)];
    final chat = FakeChatRepository()..messages = {'c-1': messages};
    final saved = FakeSavedMessagesRepository()
      ..history['m-1'] = MessageWindow(messages);
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'm-1');
    expect(
      tester
          .widget<TweenAnimationBuilder<double>>(
            find.byKey(const ValueKey('saved-message-highlight')),
          )
          .duration,
      const Duration(milliseconds: 300),
    );
  });

  testWidgets('missing target reports it without changing normal chat', (
    tester,
  ) async {
    final chat = FakeChatRepository()
      ..messages = {
        'c-1': [message(text: 'Newest', sequence: 1)],
      };
    final saved = FakeSavedMessagesRepository();
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'missing');
    expect(
      find.text("This message isn't on this phone right now."),
      findsOneWidget,
    );
    expect(find.text('Newest'), findsOneWidget);
  });

  testWidgets('a parked target is removed from the open window', (
    tester,
  ) async {
    final chat = FakeChatRepository()
      ..messages = {
        'c-1': [message(text: 'Newest', sequence: 2)],
      };
    final saved = FakeSavedMessagesRepository()
      ..history['old'] = MessageWindow([
        message(text: 'Newest', sequence: 2),
        message(id: 'old', text: 'Old message', sequence: 1),
      ]);
    addTearDown(saved.changes.close);
    await pumpConversation(tester, chat, saved, messageId: 'old');
    expect(find.text('Old message'), findsOneWidget);
    saved.history.remove('old');
    saved.changes.add(null);
    await tester.pumpAndSettle();
    expect(find.text('Old message'), findsNothing);
    expect(find.text('Newest'), findsOneWidget);
  });

  testWidgets('saved bookmark has a screen reader name at large RTL text', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(320, 640)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final semantics = tester.ensureSemantics();
    final chat = FakeChatRepository()
      ..messages = {
        'c-1': [message(text: 'Saved text', sequence: 1, saved: true)],
      };
    final saved = FakeSavedMessagesRepository();
    addTearDown(saved.changes.close);
    await tester.pumpWidget(
      relayTestApp(
        const Directionality(
          textDirection: TextDirection.rtl,
          child: ConversationScreen(conversationId: 'c-1'),
        ),
        textScaler: doubleTextScaler,
        overrides: [
          chatRepositoryProvider.overrideWithValue(chat),
          savedMessagesAvailableProvider.overrideWithValue(true),
          savedMessagesRepositoryProvider.overrideWithValue(saved),
        ],
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.bookmark_rounded), findsOneWidget);
    expect(find.bySemanticsLabel(RegExp('Saved message')), findsOneWidget);
    expect(tester.takeException(), isNull);
    semantics.dispose();
  });
}
