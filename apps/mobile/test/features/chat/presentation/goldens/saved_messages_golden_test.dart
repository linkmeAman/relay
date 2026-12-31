import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/domain/saved_message.dart';

import '../../../../support/chat_fakes.dart';
import '../../../../support/saved_messages_fake.dart';
import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of saved messages: the page in its states, the menu
/// of a message with Save, and a chat with saved messages (UID-040, ADR-080).
void main() {
  screenGoldens({
    'saved_messages': const ScreenScene(
      location: AppRoutes.savedMessages,
      saved: _some,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
    'saved_messages_empty': const ScreenScene(
      location: AppRoutes.savedMessages,
    ),
    'saved_messages_nothing_found': const ScreenScene(
      location: AppRoutes.savedMessages,
      saved: _some,
      arrange: _searchInVain,
    ),
    'saved_messages_unavailable': const ScreenScene(
      location: AppRoutes.savedMessages,
      saved: _someMissing,
    ),
    'message_options_save': const ScreenScene(
      location: '/conversations/c-1',
      chat: _chat,
      arrange: _openOptions,
    ),
    'conversation_saved': const ScreenScene(
      location: '/conversations/c-1',
      chat: _chat,
    ),
  });
}

/// Past the pause the search waits for before it asks.
Future<void> _searchInVain(WidgetTester tester) async {
  await tester.enterText(find.byType(TextField), 'umbrella');
  await tester.pump(const Duration(seconds: 1));
}

Future<void> _openOptions(WidgetTester tester) =>
    tester.longPress(find.text('Yes, count me in!'));

SavedMessage _entry(
  String id,
  String peer,
  String text,
  DateTime sentAt, {
  bool mine = false,
}) => SavedMessage(
  messageId: id,
  conversationId: 'c-$peer',
  peerName: peer,
  senderIsMe: mine,
  text: text,
  sentAt: sentAt,
  savedAt: sampleTime(12, 0),
);

FakeSavedMessagesRepository _some() =>
    FakeSavedMessagesRepository()
      ..items.addAll([
        _entry(
          'm-3',
          'asha',
          'Meet at the gate at five, then we walk to the field together. Bring '
              'the blue ticket, the ball and two bottles of water, and call me '
              'when you are at the station so that nobody has to wait outside.',
          sampleTime(11, 2),
        ),
        _entry(
          'm-2',
          'rohan',
          'The book is called The Hidden Life of Trees',
          sampleTime(10, 20, month: 11, day: 28),
        ),
        _entry(
          'm-1',
          'asha',
          '14 Garden Road, second floor',
          sampleTime(9, 15, month: 10, day: 3),
          mine: true,
        ),
      ]);

FakeSavedMessagesRepository _someMissing() => _some()
  ..unavailable.addAll([
    for (final id in ['m-8', 'm-9'])
      UnavailableSavedMessage(
        messageId: id,
        conversationId: 'c-asha',
        savedAt: sampleTime(12, 0),
      ),
  ]);

/// A received and an own message are saved.
FakeChatRepository _chat() => FakeChatRepository()
  ..myHandle = 'meera'
  ..conversations = [
    conversation(
      peerHandle: 'asha',
      preview: 'See you there',
      kind: PreviewKind.self,
      lastSequence: 4,
      lastRead: 4,
      at: sampleTime(11, 3),
    ),
  ]
  ..messages = {
    'c-1': [
      message(
        id: 'm-4',
        text: 'See you there',
        status: ChatMessageStatus.delivered,
        saved: true,
        sequence: 4,
        at: sampleTime(11, 3),
      ),
      message(
        id: 'm-3',
        mine: false,
        text: 'Meet at the gate at five, then we walk to the field together',
        saved: true,
        sequence: 3,
        at: sampleTime(11, 2),
      ),
      message(
        id: 'm-2',
        text: 'Yes, count me in!',
        status: ChatMessageStatus.read,
        sequence: 2,
        at: sampleTime(10, 44),
      ),
      message(
        id: 'm-1',
        mine: false,
        text: 'Are you coming to the match on Saturday?',
        sequence: 1,
        at: sampleTime(10, 41),
      ),
    ],
  };
