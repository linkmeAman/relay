import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/components/relay_message_card.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/domain/message_card.dart';
import 'package:relay/features/chat/presentation/chat_extras.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';

import '../../../core/ui/components/harness.dart' show usePhone;
import '../../../support/chat_fakes.dart';
import '../../../support/pump.dart';

class FakeExtras implements ChatExtras {
  FakeExtras({this.canRemind = true, this.allowCopy = true});

  @override
  final bool canRemind;
  bool allowCopy;
  final List<String> calls = [];

  @override
  Widget today(BuildContext context) => const Text('TODAY');

  @override
  bool shows(MessageCard card) => true;

  @override
  Widget card(
    BuildContext context, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  }) => Text('CARD ${card.runtimeType} $senderIsMe');

  @override
  bool canCopy(
    WidgetRef ref, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  }) => allowCopy;

  @override
  void watchChat(WidgetRef ref, String conversationId) {}

  @override
  List<ChatExtraAction> actions(BuildContext context, String conversationId) =>
      [
        ChatExtraAction(
          label: 'Do it',
          icon: Icons.star_rounded,
          onTap: () => calls.add('action $conversationId'),
        ),
      ];

  @override
  void remindMe(BuildContext context, String conversationId, String text) =>
      calls.add('remind $conversationId $text');
}

const _body = 'Reminder: Buy milk\n[relay reminder 1]';
final _card = SharedReminderCard(
  reminderId: '23456789ab',
  text: 'Buy milk',
  dueAt: DateTime(2027),
);

ChatMessage _message({
  bool mine = false,
  bool parked = false,
  ChatMessageStatus status = ChatMessageStatus.sent,
}) => ChatMessage(
  id: 'm-1',
  clientMessageId: 'm-1-client',
  conversationId: 'c-1',
  senderIsMe: mine,
  text: parked ? null : _body,
  sentAt: DateTime(2026, 12, 31, 9, 41),
  status: status,
  parked: parked,
  sequence: status == ChatMessageStatus.failed ? null : 1,
  card: parked ? null : _card,
);

Future<void> _pump(
  WidgetTester tester,
  FakeChatRepository repository,
  Widget child, {
  ChatExtras? extras,
  TextScaler textScaler = TextScaler.noScaling,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      child,
      overrides: [
        chatRepositoryProvider.overrideWithValue(repository),
        if (extras != null) chatExtrasProvider.overrideWithValue(extras),
      ],
      textScaler: textScaler,
    ),
  );
  await tester.pumpAndSettle();
}

const _chat = ConversationScreen(conversationId: 'c-1');

void main() {
  testWidgets('a card stands in place of its text, which copying keeps', (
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
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [_message()],
      };
    await _pump(tester, repository, _chat, extras: FakeExtras());
    expect(find.text('CARD SharedReminderCard false'), findsOneWidget);
    expect(find.textContaining('[relay'), findsNothing);

    await tester.longPress(find.text('CARD SharedReminderCard false'));
    await tester.pumpAndSettle();
    expect(find.text('Remind me'), findsNothing);
    await tester.tap(find.text('Copy text'));
    await tester.pumpAndSettle();
    expect(copied, [_body]);
  });

  testWidgets('a card whose text may not be copied has no menu or action', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [_message()],
      };
    await _pump(
      tester,
      repository,
      _chat,
      extras: FakeExtras(allowCopy: false),
    );
    await tester.longPress(find.byType(RelayMessageCard));
    await tester.pumpAndSettle();
    expect(find.text('Copy text'), findsNothing);
    expect(find.byType(RelaySheetBody), findsNothing);
    expect(
      tester
          .getSemantics(find.bySemanticsLabel(RegExp(r'(?:^|\n)@alice, ')))
          .getSemanticsData()
          .hasAction(SemanticsAction.longPress),
      isFalse,
    );
    handle.dispose();
  });

  testWidgets('without extras a card is ordinary text and nothing is added', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [_message()],
      };
    await _pump(tester, repository, _chat);
    expect(find.text(_body), findsOneWidget);
    expect(find.byTooltip('Add'), findsNothing);
    await tester.longPress(find.text(_body));
    await tester.pumpAndSettle();
    expect(find.text('Remind me'), findsNothing);
  });

  testWidgets('a removed card shows that it was removed', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [_message(parked: true)],
      };
    await _pump(tester, repository, _chat, extras: FakeExtras());
    expect(find.byType(RelayMessageBubble), findsOneWidget);
    expect(find.textContaining('CARD'), findsNothing);
  });

  testWidgets('a card that was not sent can be tried again', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [_message(mine: true, status: ChatMessageStatus.failed)],
      };
    await _pump(tester, repository, _chat, extras: FakeExtras());
    await tester.tap(find.text('CARD SharedReminderCard true'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(repository.retryCalls, 1);
  });

  testWidgets('a text can become a reminder, where the phone has them', (
    tester,
  ) async {
    for (final canRemind in [true, false]) {
      final extras = FakeExtras(canRemind: canRemind);
      await _pump(
        tester,
        FakeChatRepository(),
        KeyedSubtree(key: ValueKey(canRemind), child: _chat),
        extras: extras,
      );
      await tester.longPress(find.text('See you at 12'));
      await tester.pumpAndSettle();
      if (canRemind) {
        await tester.tap(find.text('Remind me'));
        await tester.pumpAndSettle();
        expect(extras.calls, ['remind c-1 See you at 12']);
      } else {
        expect(find.text('Remind me'), findsNothing);
      }
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('the + button offers what other features add', (tester) async {
    final handle = tester.ensureSemantics();
    final extras = FakeExtras();
    await _pump(tester, FakeChatRepository(), _chat, extras: extras);
    await tester.tap(find.byTooltip('Add'));
    await tester.pumpAndSettle();
    await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
    await tester.tap(find.text('Do it'));
    await tester.pumpAndSettle();
    expect(extras.calls, ['action c-1']);
    handle.dispose();
  });

  testWidgets('a blocked chat has no + button', (tester) async {
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(
          contact: const ContactState(
            blockedByMe: true,
            endedByMe: false,
            canBlock: true,
          ),
        ),
      ];
    await _pump(tester, repository, _chat, extras: FakeExtras());
    expect(find.byTooltip('Add'), findsNothing);
  });

  testWidgets('the list names a card in words, with today on top', (
    tester,
  ) async {
    ConversationSummary row(String id, String handle, MessageCard card) =>
        ConversationSummary(
          id: id,
          peerHandle: handle,
          lastActivityAt: DateTime(2026, 12, 31, 9, 41),
          lastMessagePreview: 'Raw text [relay …',
          previewKind: PreviewKind.peer,
          previewState: PreviewState.sent,
          lastMessageCard: card,
        );
    final repository = FakeChatRepository()
      ..conversations = [
        row(
          'c-1',
          'alice',
          const PuzzleCard(puzzleId: 'd-2026-12-31', seconds: 222, hints: 0),
        ),
        row(
          'c-2',
          'bob',
          SharedReminderCard(
            reminderId: '23456789ab',
            text: 'Buy milk',
            dueAt: DateTime(2027),
          ),
        ),
        row(
          'c-3',
          'cleo',
          const ReminderFinishedCard(reminderId: '23456789ab', text: 'Call'),
        ),
        row(
          'c-4',
          'mika',
          const PickCard(day: '2026-12-31', choice: PickChoice.second),
        ),
      ];
    await _pump(tester, repository, const ChatsScreen(), extras: FakeExtras());
    expect(find.text('Campfire puzzle solved'), findsOneWidget);
    expect(find.text('Fireside question'), findsOneWidget);
    expect(find.text('Reminder: Buy milk'), findsOneWidget);
    expect(find.text('Done: Call'), findsOneWidget);
    expect(find.textContaining('Raw text'), findsNothing);
    expect(
      tester.getBottomLeft(find.text('TODAY')).dy,
      lessThan(tester.getTopLeft(find.text('@bob')).dy),
    );
    expect(find.text('@cleo'), findsOneWidget);
  });

  testWidgets('today also shows before the first chat, on a small phone', (
    tester,
  ) async {
    usePhone(tester);
    final repository = FakeChatRepository()..conversations = [];
    await _pump(
      tester,
      repository,
      const ChatsScreen(),
      extras: FakeExtras(),
      textScaler: doubleTextScaler,
    );
    expect(find.text('TODAY'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
