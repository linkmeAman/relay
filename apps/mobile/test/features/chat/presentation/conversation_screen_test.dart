import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/core/ui/components/relay_unread_divider.dart';
import 'package:relay/core/ui/motion/relay_enter.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/tokens/relay_layout.dart';
import 'package:relay/core/ui/tokens/relay_spacing.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/chat_fakes.dart';
import '../../../support/chat_info_fakes.dart';
import '../../../support/pump.dart';
import '../../../support/saved_messages_fake.dart';

List<Override> overrides(FakeChatRepository repository) => [
  chatRepositoryProvider.overrideWithValue(repository),
  savedMessagesRepositoryProvider.overrideWithValue(
    FakeSavedMessagesRepository(),
  ),
];

Future<void> pumpChat(
  WidgetTester tester,
  FakeChatRepository repository, {
  TextScaler textScaler = TextScaler.noScaling,
  bool reducedMotion = false,
  bool alwaysUse24HourFormat = false,
  ThemeData? theme,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      Builder(
        builder: (context) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(disableAnimations: reducedMotion),
          child: const ConversationScreen(conversationId: 'c-1'),
        ),
      ),
      overrides: overrides(repository),
      textScaler: textScaler,
      alwaysUse24HourFormat: alwaysUse24HourFormat,
      theme: theme,
    ),
  );
  await tester.pumpAndSettle();
}

final Finder composerField = find.widgetWithText(TextField, 'Message');

IconButton sendButton(WidgetTester tester) => tester.widget<IconButton>(
  find.ancestor(of: find.byTooltip('Send'), matching: find.byType(IconButton)),
);

/// [count] peer messages, newest first, one minute apart, sequences 1…count.
List<ChatMessage> history(int count) {
  final start = DateTime.now().subtract(Duration(minutes: count));
  return [
    for (var sequence = count; sequence >= 1; sequence -= 1)
      message(
        id: 'm-$sequence',
        mine: false,
        text: 'Message $sequence',
        sequence: sequence,
        at: start.add(Duration(minutes: sequence)),
      ),
  ];
}

void main() {
  testWidgets('deleted_chat_open_and_info retains draft and disables sending', (
    tester,
  ) async {
    final repository = FakeChatRepository();
    await pumpChat(tester, repository);
    await tester.enterText(composerField, 'keep this draft');
    repository.setConversations([
      conversation(peerHandle: 'hidden', peerDeleted: true),
    ]);
    await tester.pumpAndSettle();
    expect(find.text('Deleted user'), findsOneWidget);
    final avatar = find.descendant(
      of: find.byType(AppBar),
      matching: find.byType(RelayAvatar),
    );
    expect(tester.widget<RelayAvatar>(avatar).handle, isNull);
    expect(find.textContaining('hidden'), findsNothing);
    expect(find.text("You can't message this user."), findsOneWidget);
    expect(repository.drafts['c-1'], 'keep this draft');
    expect(repository.sentTexts, isEmpty);
  });

  testWidgets('an empty deleted chat names the deleted user', (tester) async {
    final repository = FakeChatRepository()
      ..conversations = [conversation(peerHandle: 'hidden', peerDeleted: true)]
      ..messages = {'c-1': []};
    await pumpChat(tester, repository);
    expect(find.text('Deleted user'), findsNWidgets(2));
    expect(find.textContaining('hidden'), findsNothing);
  });

  testWidgets('deleted_peer_menu only offers chat info', (tester) async {
    final repository = FakeChatRepository()
      ..conversations = [conversation(peerHandle: 'hidden', peerDeleted: true)];
    await pumpChat(tester, repository);
    await tester.tap(find.byTooltip('More chat options'));
    await tester.pumpAndSettle();
    expect(find.text('Chat info'), findsOneWidget);
    expect(find.text('Copy username'), findsNothing);
    expect(find.text('Block'), findsNothing);
    expect(find.text('Unblock'), findsNothing);
  });

  for (final theme in [
    AppTheme.forLook(RelayLook.fresh),
    AppTheme.forLook(RelayLook.pop),
  ]) {
    testWidgets('deleted_message_semantics at 200% in ${theme.brightness}', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final repository = FakeChatRepository()
        ..conversations = [
          conversation(peerHandle: 'hidden', peerDeleted: true),
        ]
        ..messages = {
          'c-1': [message(mine: false, text: 'hidden body', parked: true)],
        };
      await pumpChat(
        tester,
        repository,
        textScaler: doubleTextScaler,
        theme: theme,
      );
      expect(find.text('Message deleted'), findsOneWidget);
      expect(find.text('hidden body'), findsNothing);
      expect(
        find.bySemanticsLabel('Chat info for Deleted user'),
        findsOneWidget,
      );
      final labels = [
        for (final node in tester.semantics.simulatedAccessibilityTraversal())
          node.label,
      ];
      expect(
        labels.where(
          (label) =>
              label.startsWith('Deleted user, ') &&
              label.endsWith('. Message deleted'),
        ),
        hasLength(1),
      );
      expect(labels.where((label) => label.contains('hidden')), isEmpty);
      await tester.longPress(find.text('Message deleted'));
      await tester.pumpAndSettle();
      expect(find.text('Copy text'), findsNothing);
      semantics.dispose();
    });
  }

  // Ported: "conversation shows its loading state".
  testWidgets('conversation shows its loading state', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1'),
        overrides: overrides(_PendingChatRepository()),
      ),
    );
    await tester.pump();

    expect(find.byType(CircularProgressIndicator), findsWidgets);
    expect(find.text('Loading messages'), findsOneWidget);
  });

  // Ported: "conversation shows its empty state" (copy per design/14 §3.2);
  // the composer stays usable.
  testWidgets('conversation shows its empty state', (tester) async {
    final repository = FakeChatRepository()..messages = {'c-1': const []};
    await pumpChat(tester, repository);

    expect(find.text('Say hi to @alice'), findsOneWidget);
    expect(
      find.text('Write a message to start the conversation.'),
      findsOneWidget,
    );
    expect(composerField, findsOneWidget);
  });

  // Ported unchanged.
  testWidgets('conversation shows its error state', (tester) async {
    await pumpChat(tester, _FailingChatRepository());

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.text('Retry'), findsOneWidget);
  });

  testWidgets('the header shows the looked-up username', (tester) async {
    await pumpChat(tester, FakeChatRepository());

    expect(
      find.descendant(of: find.byType(AppBar), matching: find.text('@alice')),
      findsOneWidget,
    );
    expect(find.text('@Chats'), findsNothing);
  });

  testWidgets('the header says Chat when the chat is not stored', (
    tester,
  ) async {
    await pumpChat(tester, FakeChatRepository()..conversations = const []);

    expect(
      find.descendant(of: find.byType(AppBar), matching: find.text('Chat')),
      findsOneWidget,
    );
  });

  // Ported: "conversation renders messages with the newest anchored below";
  // the chips now say Today and Yesterday (design/11 §8).
  testWidgets('conversation renders messages with the newest anchored below', (
    tester,
  ) async {
    final now = DateTime.now();
    final today = DateTime(now.year, now.month, now.day, 0, 30);
    final yesterday = today.subtract(const Duration(hours: 4));
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-new',
            text: 'Newest',
            at: today.add(const Duration(minutes: 1)),
          ),
          message(id: 'm-old', mine: false, text: 'Older', at: today),
          message(
            id: 'm-yesterday',
            mine: false,
            text: 'From yesterday',
            at: yesterday,
          ),
        ],
      };
    await pumpChat(tester, repository);

    expect(find.text('Newest'), findsOneWidget);
    expect(find.text('Older'), findsOneWidget);
    expect(find.text('From yesterday'), findsOneWidget);
    // The reversed list keeps the newest message at the bottom of the viewport.
    expect(
      tester.getCenter(find.text('Newest')).dy,
      greaterThan(tester.getCenter(find.text('Older')).dy),
    );
    // One chip per day.
    expect(find.text('Today'), findsOneWidget);
    expect(find.text('Yesterday'), findsOneWidget);
  });

  testWidgets('bubbles show and speak the time on the phone clock', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final now = DateTime.now();
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-failed',
            text: 'Not out',
            status: ChatMessageStatus.failed,
            at: DateTime(now.year, now.month, now.day, 20, 17),
          ),
          message(
            id: 'm-today',
            mine: false,
            text: 'Today text',
            at: DateTime(now.year, now.month, now.day, 20, 15),
          ),
          message(
            id: 'm-older',
            mine: false,
            text: 'Older text',
            at: DateTime(now.year, now.month, now.day - 1, 21, 5),
          ),
        ],
      };

    // Changing the phone's setting while the chat is open updates it too.
    for (final (use24Hour, failed, today, older) in [
      (false, '8:17\u202fPM', '8:15\u202fPM', '9:05\u202fPM'),
      (true, '20:17', '20:15', '21:05'),
    ]) {
      await pumpChat(tester, repository, alwaysUse24HourFormat: use24Hour);

      expect(find.text(failed), findsOneWidget);
      expect(find.text(today), findsOneWidget);
      expect(find.text(older), findsOneWidget);
      expect(
        find.bySemanticsLabel('@alice, $today. Today text'),
        findsOneWidget,
      );
      expect(
        find.bySemanticsLabel('@alice, $older. Older text'),
        findsOneWidget,
      );
    }
    handle.dispose();
  });

  testWidgets('bubbles of one group get baton positions', (tester) async {
    final at = DateTime.now().subtract(const Duration(minutes: 10));
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'c',
            text: 'Third',
            at: at.add(const Duration(minutes: 2)),
          ),
          message(
            id: 'b',
            text: 'Second',
            at: at.add(const Duration(minutes: 1)),
          ),
          message(id: 'a', text: 'First', at: at),
        ],
      };
    await pumpChat(tester, repository);

    RelayBubblePosition positionOf(String text) => tester
        .widget<RelayMessageBubble>(
          find.ancestor(
            of: find.text(text),
            matching: find.byType(RelayMessageBubble),
          ),
        )
        .position;
    expect(positionOf('First'), RelayBubblePosition.first);
    expect(positionOf('Second'), RelayBubblePosition.middle);
    expect(positionOf('Third'), RelayBubblePosition.last);
  });

  testWidgets('the unread divider sits above the first unread message', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..conversations = [conversation(lastRead: 2, unread: 2)]
      ..messages = {'c-1': history(4)};
    await pumpChat(tester, repository);

    expect(find.byType(RelayUnreadDivider), findsOneWidget);
    expect(find.text('New messages'), findsOneWidget);
    final divider = tester.getCenter(find.byType(RelayUnreadDivider)).dy;
    expect(divider, greaterThan(tester.getCenter(find.text('Message 2')).dy));
    expect(divider, lessThan(tester.getCenter(find.text('Message 3')).dy));
  });

  testWidgets('a visible reset-seeded chat reports its read position', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..conversations = [conversation(lastRead: 4)]
      ..messages = {'c-1': history(4)};
    await pumpChat(tester, repository);
    await tester.pump(const Duration(milliseconds: 300));
    expect(repository.markedRead.single.upTo, 4);
  });

  testWidgets('markRead marks the newest sequence after 300 ms', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..conversations = [conversation(lastRead: 2, unread: 2)]
      ..messages = {'c-1': history(4)};
    await pumpChat(tester, repository);
    expect(repository.markedRead, isEmpty);

    await tester.pump(const Duration(milliseconds: 300));
    expect(repository.markedRead, [(conversationId: 'c-1', upTo: 4)]);

    repository.setMessages('c-1', history(5));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 200));
    expect(repository.markedRead, hasLength(1));
    await tester.pump(const Duration(milliseconds: 100));
    expect(repository.markedRead.last.upTo, 5);
  });

  testWidgets('scrolled up: no markRead, the jump button counts new messages', (
    tester,
  ) async {
    final repository = FakeChatRepository()..messages = {'c-1': history(40)};
    await pumpChat(tester, repository);
    final marked = repository.markedRead.length;
    expect(find.byTooltip('Jump to latest'), findsNothing);

    await tester.drag(find.byType(ListView), const Offset(0, 900));
    await tester.pumpAndSettle();
    expect(find.byTooltip('Jump to latest'), findsOneWidget);
    expect(find.byType(RelayBadge), findsNothing);

    repository.setMessages('c-1', history(42));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(repository.markedRead, hasLength(marked));
    expect(find.text('2'), findsOneWidget);

    await tester.tap(find.byTooltip('Jump to latest'));
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.byTooltip('Jump to latest'), findsNothing);
    expect(repository.markedRead.last.upTo, 42);
  });

  testWidgets('load older triggers once per request and shows a spinner', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..messages = {'c-1': history(40)}
      ..loadOlderGate = Completer<void>();
    await pumpChat(tester, repository);

    await tester.fling(find.byType(ListView), const Offset(0, 3000), 3000);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await tester.drag(find.byType(ListView), const Offset(0, 300));
    await tester.pump();

    expect(repository.loadOlderCalls, 1);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);

    repository.loadOlderGate!.complete();
    await tester.pumpAndSettle();
    expect(find.byType(CircularProgressIndicator), findsNothing);
  });

  // Ported: "a sent message goes from pending to sent".
  testWidgets('a sent message goes from pending to sent', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {'c-1': const []}
      ..sendGate = Completer<void>();
    await pumpChat(tester, repository);

    await tester.enterText(composerField, 'Hello there');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    expect(find.byIcon(Icons.schedule_rounded), findsOneWidget);
    expect(find.byIcon(Icons.check_rounded), findsNothing);

    repository.sendGate!.complete();
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.check_rounded), findsOneWidget);
  });

  testWidgets('send clears the field only after it succeeded', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {'c-1': const []}
      ..sendGate = Completer<void>();
    await pumpChat(tester, repository);

    await tester.enterText(composerField, 'Hello there');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    expect(find.widgetWithText(TextField, 'Hello there'), findsOneWidget);

    repository.sendGate!.complete();
    await tester.pumpAndSettle();
    expect(find.widgetWithText(TextField, 'Hello there'), findsNothing);
    expect(repository.sentTexts, ['Hello there']);
  });

  testWidgets('a failed send keeps the text and says why', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {'c-1': const []}
      ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
    await pumpChat(tester, repository);

    await tester.enterText(composerField, 'Hello there');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pumpAndSettle();

    expect(find.widgetWithText(TextField, 'Hello there'), findsOneWidget);
    // Queueing a message only writes on this phone, so storage is what failed.
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.text("Your local data couldn't be opened. Try again."),
      ),
      findsOneWidget,
    );
  });

  testWidgets('text typed while sending survives the send', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {'c-1': const []}
      ..sendGate = Completer<void>();
    await pumpChat(tester, repository);

    await tester.enterText(composerField, 'Hello');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    await tester.enterText(composerField, 'Hello, and more');
    await tester.pump();

    repository.sendGate!.complete();
    await tester.pumpAndSettle();
    final field = tester.widget<TextField>(find.byType(TextField));
    expect(field.controller!.text, ', and more');
    expect(repository.sentTexts, ['Hello']);
  });

  // Ported: "the send button is enabled only for text".
  testWidgets('the send button is enabled only for text', (tester) async {
    final repository = FakeChatRepository()..messages = {'c-1': const []};
    await pumpChat(tester, repository);

    expect(sendButton(tester).onPressed, isNull);

    await tester.enterText(composerField, '   ');
    await tester.pump();
    expect(sendButton(tester).onPressed, isNull);

    await tester.enterText(composerField, 'Hello');
    await tester.pump();
    expect(sendButton(tester).onPressed, isNotNull);
  });

  testWidgets('the composer counts bytes near the limit and blocks over it', (
    tester,
  ) async {
    final repository = FakeChatRepository()..messages = {'c-1': const []};
    await pumpChat(tester, repository);

    await tester.enterText(composerField, 'a' * 7000);
    await tester.pump();
    expect(find.textContaining('bytes left'), findsNothing);

    await tester.enterText(composerField, 'a' * 8191);
    await tester.pump();
    expect(find.text('1 byte left'), findsOneWidget);

    await tester.enterText(composerField, 'é' * 4000);
    await tester.pump();
    expect(find.text('192 bytes left'), findsOneWidget);
    expect(sendButton(tester).onPressed, isNotNull);

    await tester.enterText(composerField, 'é' * 4097);
    await tester.pump();
    expect(find.text('That message is too long.'), findsOneWidget);
    expect(sendButton(tester).onPressed, isNull);
  });

  // Ported: "a failed message retries when tapped". Tapping now opens the
  // options sheet (design/14 §3.2), whose Try again retries.
  testWidgets('a failed message retries from its options', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-failed',
            text: 'Not sent yet',
            status: ChatMessageStatus.failed,
          ),
        ],
      };
    await pumpChat(tester, repository);

    expect(find.text('Not sent · Tap for options'), findsOneWidget);
    await tester.tap(find.text('Not sent · Tap for options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();

    expect(repository.retryCalls, 1);
    expect(find.text('Not sent · Tap for options'), findsNothing);
  });

  testWidgets('deleting a failed message confirms, then discards it', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-failed',
            clientId: 'failed-client',
            text: 'Not sent yet',
            status: ChatMessageStatus.failed,
          ),
        ],
      };
    await pumpChat(tester, repository);

    await tester.longPress(find.text('Not sent yet'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(find.text('Delete this message?'), findsOneWidget);
    expect(
      find.text('It was never sent, so only you can see it.'),
      findsOneWidget,
    );
    expect(repository.discarded, isEmpty);

    await tester.tap(find.widgetWithText(TextButton, 'Delete'));
    await tester.pumpAndSettle();
    expect(repository.discarded, ['failed-client']);
    expect(find.text('Not sent yet'), findsNothing);
  });

  testWidgets('cancelling the delete keeps the failed message', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-failed',
            text: 'Not sent yet',
            status: ChatMessageStatus.failed,
          ),
        ],
      };
    await pumpChat(tester, repository);

    await tester.longPress(find.text('Not sent yet'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();

    expect(repository.discarded, isEmpty);
    expect(find.text('Not sent yet'), findsOneWidget);
  });

  testWidgets('long-press copies a message; a sent one has no retry', (
    tester,
  ) async {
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
    await pumpChat(tester, FakeChatRepository());

    await tester.longPress(find.text('See you at 12'));
    await tester.pumpAndSettle();
    expect(find.text('Try again'), findsNothing);
    expect(find.text('Delete'), findsNothing);
    await tester.tap(find.text('Copy text'));
    await tester.pumpAndSettle();

    expect(copied, ['See you at 12']);
    expect(find.text('Copied.'), findsOneWidget);
  });

  testWidgets('bubbles read sender, time and status as one node', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(id: 'b', text: 'Mine'),
          message(id: 'a', mine: false, text: 'Theirs'),
        ],
      };
    await pumpChat(tester, repository);

    expect(
      find.bySemanticsLabel(RegExp(r'^You, .*Sent.*Mine')),
      findsOneWidget,
    );
    expect(find.bySemanticsLabel(RegExp(r'^@alice, .*Theirs')), findsOneWidget);
    handle.dispose();
  });

  testWidgets('delivered and read messages say so and show their icon', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'b',
            text: 'Second',
            sequence: 2,
            status: ChatMessageStatus.delivered,
          ),
          message(
            id: 'a',
            text: 'First',
            sequence: 1,
            status: ChatMessageStatus.read,
          ),
        ],
      };
    await pumpChat(tester, repository);

    expect(
      find.bySemanticsLabel(RegExp(r'^You, .*Delivered.*Second')),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(RegExp(r'^You, .*Read.*First')),
      findsOneWidget,
    );
    // Both have the double check; only read has the filled circle around it.
    const readFill = ValueKey('relay-status-read-fill');
    for (final (text, fill) in [
      ('Second', findsNothing),
      ('First', findsOneWidget),
    ]) {
      final bubble = find.ancestor(
        of: find.text(text),
        matching: find.byType(RelayMessageBubble),
      );
      expect(
        find.descendant(
          of: bubble,
          matching: find.byIcon(Icons.done_all_rounded),
        ),
        findsOneWidget,
      );
      expect(find.descendant(of: bubble, matching: find.byKey(readFill)), fill);
    }
    handle.dispose();
  });

  testWidgets('the connection banner waits two seconds', (tester) async {
    final repository = FakeChatRepository()..phase = ConnectionPhase.offline;
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1'),
        overrides: overrides(repository),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Waiting for network…'), findsNothing);

    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Waiting for network…'), findsOneWidget);
  });

  testWidgets(
    'a failed history read keeps pending messages with a retry notice',
    (tester) async {
      final repository = FakeChatRepository()
        ..messages = {
          'c-1': [
            message(
              id: 'p-1',
              text: 'Sent while offline',
              status: ChatMessageStatus.pending,
            ),
          ],
        }
        ..historyFailures['c-1'] = const RelayFailure(RelayErrorCode.network);
      await pumpChat(tester, repository);

      expect(find.text('Sent while offline'), findsOneWidget);
      expect(
        find.text(
          "Couldn't load the message history. Showing what's on this device.",
        ),
        findsOneWidget,
      );
      expect(find.text('Loading messages'), findsNothing);

      repository.historyFailures.clear();
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();

      expect(repository.watchMessagesCalls, 2);
      expect(find.text('Sent while offline'), findsOneWidget);
      expect(
        find.text(
          "Couldn't load the message history. Showing what's on this device.",
        ),
        findsNothing,
      );
    },
  );

  testWidgets(
    'an empty chat whose history failed still shows its empty state',
    (tester) async {
      final repository = FakeChatRepository()
        ..messages = {'c-1': const []}
        ..historyFailures['c-1'] = const RelayFailure(RelayErrorCode.network);
      await pumpChat(tester, repository);

      expect(find.text('Say hi to @alice'), findsOneWidget);
      expect(
        find.text(
          "Couldn't load the message history. Showing what's on this device.",
        ),
        findsOneWidget,
      );
    },
  );

  testWidgets('a new outgoing bubble rises in', (tester) async {
    final repository = FakeChatRepository()..sendGate = Completer<void>();
    await pumpChat(tester, repository);

    await tester.enterText(composerField, 'Hello there');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 16));

    final enter = find.ancestor(
      of: find.descendant(
        of: find.byType(RelayMessageBubble),
        matching: find.text('Hello there'),
      ),
      matching: find.byType(RelayEnter),
    );
    final opacity = tester.widget<Opacity>(
      find.descendant(of: enter, matching: find.byType(Opacity)).first,
    );
    expect(opacity.opacity, lessThan(1));
    repository.sendGate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('reduced motion: a new bubble appears without animation', (
    tester,
  ) async {
    final repository = FakeChatRepository()..sendGate = Completer<void>();
    await pumpChat(tester, repository, reducedMotion: true);

    await tester.enterText(composerField, 'Hello there');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();

    final enter = find.ancestor(
      of: find.descendant(
        of: find.byType(RelayMessageBubble),
        matching: find.text('Hello there'),
      ),
      matching: find.byType(RelayEnter),
    );
    final opacity = tester.widget<Opacity>(
      find.descendant(of: enter, matching: find.byType(Opacity)).first,
    );
    expect(opacity.opacity, 1);
    repository.sendGate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('the chat survives 200% text', (tester) async {
    final repository = FakeChatRepository()
      ..conversations = [conversation(lastRead: 1)]
      ..messages = {
        'c-1': [
          ...history(3),
          message(
            id: 'f',
            text: 'A failed message with some length',
            status: ChatMessageStatus.failed,
          ),
        ],
      };
    await pumpChat(tester, repository, textScaler: doubleTextScaler);

    expect(tester.takeException(), isNull);
    expect(find.text('Message 3'), findsOneWidget);
  });

  testWidgets(
    'queued bubbles hiding unread messages prevent markRead until visible',
    (tester) async {
      final base = DateTime.now().subtract(const Duration(minutes: 30));
      final queued = [
        for (var i = 25; i >= 1; i -= 1)
          message(
            id: 'q-$i',
            text: 'Queued $i',
            status: ChatMessageStatus.pending,
            at: base.add(Duration(minutes: 10 + i)),
          ),
      ];
      final confirmed = history(4);
      final repository = FakeChatRepository()
        ..conversations = [conversation(lastRead: 2, unread: 2)]
        ..messages = {
          'c-1': [...queued, ...confirmed],
        };
      await pumpChat(tester, repository);
      expect(find.text('Message 4'), findsNothing);

      await tester.pump(const Duration(milliseconds: 400));
      expect(repository.markedRead, isEmpty);

      repository.setMessages('c-1', confirmed);
      await tester.pumpAndSettle();
      await tester.pump(const Duration(milliseconds: 400));
      expect(repository.markedRead, [(conversationId: 'c-1', upTo: 4)]);
    },
  );

  testWidgets(
    'viewport resize hiding unread bubbles cancels pending markRead',
    (tester) async {
      final base = DateTime.now().subtract(const Duration(minutes: 30));
      final queued = [
        for (var i = 5; i >= 1; i -= 1)
          message(
            id: 'q-$i',
            text: 'Queued $i',
            status: ChatMessageStatus.pending,
            at: base.add(Duration(minutes: 10 + i)),
          ),
      ];
      final repository = FakeChatRepository()
        ..conversations = [conversation(lastRead: 2, unread: 2)]
        ..messages = {
          'c-1': [...queued, ...history(4)],
        };
      final insets = ValueNotifier<EdgeInsets>(EdgeInsets.zero);
      addTearDown(insets.dispose);

      await tester.pumpWidget(
        relayTestApp(
          ValueListenableBuilder<EdgeInsets>(
            valueListenable: insets,
            builder: (context, viewInsets, child) => MediaQuery(
              data: MediaQuery.of(context).copyWith(viewInsets: viewInsets),
              child: child!,
            ),
            child: const ConversationScreen(conversationId: 'c-1'),
          ),
          overrides: overrides(repository),
        ),
      );
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(find.text('Message 4'), findsOneWidget);
      expect(repository.markedRead, isEmpty);

      // Opening the keyboard shrinks the ListView without scrolling, pushing
      // Message 4 off the top of the viewport while the debounce is pending.
      insets.value = const EdgeInsets.only(bottom: 350);
      await tester.pump();
      await tester.pump();
      expect(tester.getSize(find.byType(ListView)).height, lessThan(200));
      expect(find.text('Message 4'), findsNothing);
      await tester.pump(const Duration(milliseconds: 400));
      expect(repository.markedRead, isEmpty);
    },
  );

  testWidgets('shows non-blocking credentialsUnsaved warning (F8)', (
    tester,
  ) async {
    final unsaved = ValueNotifier<bool>(true);
    addTearDown(unsaved.dispose);

    await tester.pumpWidget(
      relayTestApp(
        ConversationScreen(conversationId: 'c-1', credentialsUnsaved: unsaved),
        overrides: overrides(FakeChatRepository()),
      ),
    );
    await tester.pumpAndSettle();

    const warning =
        'Your sign-in could not be saved on this device; '
        'you may need to sign in again next time.';
    expect(find.text(warning), findsOneWidget);
    expect(find.text('See you at 12'), findsOneWidget);

    unsaved.value = false;
    await tester.pumpAndSettle();
    expect(find.text(warning), findsNothing);
  });

  testWidgets('history notice matches credentials warning width, centering and '
      'gutters on wide viewports and survives 200% text', (tester) async {
    final dpr = tester.view.devicePixelRatio;
    tester.view.physicalSize = Size(1200 * dpr, 800 * dpr);
    addTearDown(tester.view.resetPhysicalSize);

    final repository = FakeChatRepository()
      ..historyFailures['c-1'] = const RelayFailure(RelayErrorCode.network);
    final unsaved = ValueNotifier<bool>(true);
    addTearDown(unsaved.dispose);

    await tester.pumpWidget(
      relayTestApp(
        ConversationScreen(conversationId: 'c-1', credentialsUnsaved: unsaved),
        overrides: overrides(repository),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);

    const historyText =
        "Couldn't load the message history. Showing what's on this device.";
    const credentialsText =
        'Your sign-in could not be saved on this device; '
        'you may need to sign in again next time.';

    final historyBanner = tester.getRect(
      find.ancestor(
        of: find.text(historyText),
        matching: find.byType(RelayBanner),
      ),
    );
    final credentialsBanner = tester.getRect(
      find.ancestor(
        of: find.text(credentialsText),
        matching: find.byType(RelayBanner),
      ),
    );
    final historyConstraint = tester.getRect(
      find
          .ancestor(
            of: find.text(historyText),
            matching: find.byType(ConstrainedBox),
          )
          .first,
    );

    expect(historyConstraint.width, lessThanOrEqualTo(RelayLayout.listWidth));
    expect(historyBanner.left, credentialsBanner.left);
    expect(historyBanner.right, credentialsBanner.right);
    expect((historyBanner.center.dx - 600).abs(), lessThanOrEqualTo(0.5));
    expect(historyConstraint.width - historyBanner.width, RelaySpacing.lg * 2);

    repository.historyFailures.clear();
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(repository.watchMessagesCalls, 2);
    expect(find.text(historyText), findsNothing);
  });

  group('the header and its menu (design/14 §3.1)', () {
    setUpAll(loadGoldenFonts);

    Finder header() => find.bySemanticsLabel('Chat info for @alice');
    final more = find.byTooltip('More chat options');

    Future<void> openMenu(WidgetTester tester) async {
      await tester.tap(more);
      await tester.pumpAndSettle();
      expect(find.byType(RelaySheetBody), findsOneWidget);
    }

    testWidgets('CI-115, CI-116 Back, one header button, the options, then '
        'the chat', (tester) async {
      final semantics = tester.ensureSemantics();
      await pumpChat(tester, FakeChatRepository());

      expect(
        tester.getSemantics(header()),
        isSemantics(
          isButton: true,
          hasTapAction: true,
          isFocusable: true,
          label: 'Chat info for @alice',
        ),
      );
      String spoken(SemanticsNode node) =>
          node.label.isEmpty ? node.tooltip : node.label;
      final order = [
        for (final node in tester.semantics.simulatedAccessibilityTraversal())
          if (spoken(node).isNotEmpty) spoken(node),
      ];
      expect(order.take(2), ['Chat info for @alice', 'More chat options']);
      expect(order.where((label) => label.contains('AL')), isEmpty);
      final message = order.indexWhere((label) => label.startsWith('You, '));
      final send = order.indexOf('Send');
      expect(message, greaterThan(1));
      expect(send, greaterThan(message));
      semantics.dispose();
    });

    testWidgets('CI-41 nothing to tap while the name loads', (tester) async {
      final repository = SummaryChatRepository()
        ..summaryGate = Completer<void>();
      await tester.pumpWidget(
        relayTestApp(
          const ConversationScreen(conversationId: 'c-1'),
          overrides: overrides(repository),
        ),
      );
      await tester.pump();
      await tester.pump();
      expect(more, findsNothing);
      expect(header(), findsNothing);

      repository.summaryGate!.complete();
      await tester.pumpAndSettle();
      expect(more, findsOneWidget);
      expect(header(), findsOneWidget);
    });

    testWidgets('they come and go with the stored chat', (tester) async {
      final repository = FakeChatRepository()..conversations = const [];
      await pumpChat(tester, repository);
      final header = find.bySemanticsLabel('Chat info for @alice');
      expect(find.text('Chat'), findsOneWidget);
      expect(more, findsNothing);

      repository.setConversations([conversation()]);
      await tester.pumpAndSettle();
      expect(header, findsOneWidget);
      expect(more, findsOneWidget);
      expect(find.text('Chat'), findsNothing);

      repository.setConversations(const []);
      await tester.pumpAndSettle();
      expect(header, findsNothing);
      expect(more, findsNothing);
      expect(find.text('Chat'), findsOneWidget);
    });

    testWidgets('CI-42, CI-51 no buttons for a chat this phone does not hold', (
      tester,
    ) async {
      await pumpChat(tester, FakeChatRepository()..conversations = const []);

      expect(find.text('Chat'), findsOneWidget);
      expect(more, findsNothing);
      expect(find.byIcon(Icons.chevron_right_rounded), findsNothing);
      await tester.tap(find.text('Chat'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });

    testWidgets('CI-62 a name that can not be read counts as unknown at once', (
      tester,
    ) async {
      final repository = SummaryChatRepository()
        ..summaryFailure = const RelayFailure(RelayErrorCode.storage);
      await tester.pumpWidget(
        relayTestApp(
          const ConversationScreen(conversationId: 'c-1'),
          overrides: overrides(repository),
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 100));

      expect(
        find.descendant(of: find.byType(AppBar), matching: find.text('Chat')),
        findsOneWidget,
      );
      expect(more, findsNothing);
      expect(header(), findsNothing);
    });

    testWidgets('CI-43 without a router a tap does nothing', (tester) async {
      await pumpChat(tester, FakeChatRepository());
      await tester.tap(header());
      await tester.pumpAndSettle();
      await openMenu(tester);
      await tester.tap(find.text('Chat info'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.byType(ConversationScreen), findsOneWidget);
    });

    testWidgets('CI-47, CI-48 the options are Chat info and Copy username', (
      tester,
    ) async {
      await pumpChat(tester, FakeChatRepository());
      await openMenu(tester);

      expect(find.text('Chat options'), findsOneWidget);
      final rows = tester
          .widgetList<RelaySettingsRow>(find.byType(RelaySettingsRow))
          .toList();
      expect(
        [for (final row in rows) (row.title, row.icon)],
        [
          ('Chat info', Icons.info_outline_rounded),
          ('Copy username', Icons.content_copy_rounded),
        ],
      );
      expect(rows.every((row) => row.onTap != null), isTrue);
    });

    testWidgets('CI-49 Copy username copies the bare username', (tester) async {
      final copied = captureClipboard(tester);
      await pumpChat(tester, FakeChatRepository());
      await openMenu(tester);
      await tester.tap(find.text('Copy username'));
      await tester.pumpAndSettle();

      expect(copied, ['alice']);
      expect(find.text('Username copied.'), findsOneWidget);
      expect(find.byType(RelaySheetBody), findsNothing);
    });

    testWidgets('CI-50 a refused copy is not called a success', (tester) async {
      captureClipboard(tester, refuse: true);
      await pumpChat(tester, FakeChatRepository());
      await openMenu(tester);
      await tester.tap(find.text('Copy username'));
      await tester.pumpAndSettle();

      expect(find.text("Couldn't copy username."), findsOneWidget);
      expect(find.text('Username copied.'), findsNothing);
      expect(tester.takeException(), isNull);
    });

    // Taps with a finger are dropped by Flutter for the rest of the frame; what
    // a screen reader or a keyboard sends is not.
    testWidgets('two quick activations open one menu and close only it', (
      tester,
    ) async {
      final copied = captureClipboard(tester);
      await tester.pumpWidget(
        relayTestApp(
          Builder(
            builder: (context) => TextButton(
              onPressed: () => Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) =>
                      const ConversationScreen(conversationId: 'c-1'),
                ),
              ),
              child: const Text('below'),
            ),
          ),
          overrides: overrides(FakeChatRepository()),
        ),
      );
      await tester.tap(find.text('below'));
      await tester.pumpAndSettle();
      void activate(FinderBase<SemanticsNode> node) {
        tester.semantics.tap(node);
        tester.semantics.tap(node);
      }

      activate(
        find.semantics.byPredicate(
          (node) => node.tooltip == 'More chat options',
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(RelaySheetBody), findsOneWidget);
      activate(find.semantics.byLabel('Copy username'));
      await tester.pumpAndSettle();
      expect(find.byType(RelaySheetBody), findsNothing);
      expect(find.byType(ConversationScreen), findsOneWidget);
      expect(copied, ['alice']);
    });

    testWidgets('CI-53 a tap outside closes the menu and nothing else', (
      tester,
    ) async {
      await pumpChat(
        tester,
        FakeChatRepository()
          ..messages = {
            'c-1': [
              for (var i = 12; i >= 1; i -= 1)
                message(
                  id: 'f-$i',
                  text: 'Failed $i',
                  status: ChatMessageStatus.failed,
                ),
            ],
          },
      );
      await openMenu(tester);
      // On a failed message, whose own tap would open its options.
      await tester.tapAt(tester.getCenter(find.text('Failed 7')));
      await tester.pumpAndSettle();
      expect(find.byType(RelaySheetBody), findsNothing);
      expect(find.text('Try again'), findsNothing);
    });

    testWidgets('CI-54 text and cursor stay while the menu is open', (
      tester,
    ) async {
      await pumpChat(tester, FakeChatRepository());
      await tester.enterText(composerField, 'Half a thought');
      final controller = tester.widget<TextField>(composerField).controller!
        ..selection = const TextSelection.collapsed(offset: 4);
      await openMenu(tester);
      await tester.tapAt(const Offset(400, 100));
      await tester.pumpAndSettle();
      expect(controller.text, 'Half a thought');
      expect(controller.selection.baseOffset, 4);
    });

    for (final (name, scale) in [
      ('normal text', TextScaler.noScaling),
      ('200% text', doubleTextScaler),
    ]) {
      for (final handle in ['bob', widestHandle]) {
        testWidgets('CI-39, CI-56, CI-118, CI-120 360 dp wide, $name, '
            '${handle.length} letters: every target is 48 dp and visible', (
          tester,
        ) async {
          final semantics = tester.ensureSemantics();
          tester.view
            ..physicalSize = const Size(360, 640)
            ..devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          await pumpChat(
            tester,
            FakeChatRepository()
              ..conversations = [conversation(peerHandle: handle)],
            textScaler: scale,
          );
          expect(tester.takeException(), isNull);

          final label = find.bySemanticsLabel('Chat info for @$handle');
          final name = tester.getSemantics(label).rect;
          expect(name.height, greaterThanOrEqualTo(48));
          final bar = tester.getRect(find.byType(AppBar));
          final hint = tester.getRect(find.byIcon(Icons.chevron_right_rounded));
          expect(hint.size, const Size.square(20));
          final options = tester.getRect(
            find.ancestor(of: more, matching: find.byType(IconButton)),
          );
          expect(options.width, greaterThanOrEqualTo(48));
          expect(options.height, greaterThanOrEqualTo(48));
          expect(options.right, lessThanOrEqualTo(360));
          expect(options.left, greaterThanOrEqualTo(hint.right));
          expect(
            bar.contains(options.bottomRight - const Offset(1, 1)),
            isTrue,
          );
          final text = tester.renderObject<RenderParagraph>(
            find.descendant(
              of: find.byType(AppBar),
              matching: find.text('@$handle'),
            ),
          );
          expect(text.didExceedMaxLines, handle == widestHandle);
          semantics.dispose();
        });
      }
    }

    testWidgets('CI-121 right to left: the bar mirrors, the name does not', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const Directionality(
            textDirection: TextDirection.rtl,
            child: ConversationScreen(conversationId: 'c-1'),
          ),
          overrides: overrides(FakeChatRepository()),
        ),
      );
      await tester.pumpAndSettle();
      final name = find.descendant(
        of: find.byType(AppBar),
        matching: find.text('\u2066@alice\u2069'),
      );
      double x(Finder finder) => tester.getCenter(finder).dx;
      expect(x(find.text('AL')), greaterThan(x(name)));
      expect(x(name), greaterThan(x(find.byIcon(Icons.chevron_right_rounded))));
      expect(x(find.byIcon(Icons.chevron_right_rounded)), greaterThan(x(more)));
      final paragraph = tester.renderObject<RenderParagraph>(name);
      double left(int offset) => paragraph
          .getBoxesForSelection(
            TextSelection(baseOffset: offset, extentOffset: offset + 1),
          )
          .single
          .left;
      // 0 is the mark that keeps the name together.
      expect(left(1), lessThan(left(2)));
    });
  });
}

/// Holds the message stream open so the loading state stays on screen.
class _PendingChatRepository extends FakeChatRepository {
  @override
  Stream<MessageWindow> watchMessages(String conversationId) =>
      Completer<MessageWindow>().future.asStream();
}

class _FailingChatRepository extends FakeChatRepository {
  @override
  Stream<MessageWindow> watchMessages(String conversationId) async* {
    throw const RelayFailure(RelayErrorCode.network);
  }
}
