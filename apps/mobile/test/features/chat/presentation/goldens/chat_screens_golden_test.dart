import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';
import 'package:relay/features/chat/domain/chat_report.dart';

import '../../../../support/chat_fakes.dart';
import '../../../../support/contact_fakes.dart';
import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of the chat list, New chat, one conversation with its
/// options, and its info page (UID-040).
void main() {
  screenGoldens({
    'chats': const ScreenScene(chat: _chats, views: criticalViews),
    'chats_draft': const ScreenScene(chat: _drafts, views: criticalViews),
    'chats_empty': const ScreenScene(chat: _noChats),
    'new_chat': const ScreenScene(
      location: AppRoutes.newChat,
      chat: _chats,
      arrange: _findRohan,
      views: criticalFieldViews,
    ),
    'new_chat_idle': const ScreenScene(
      location: AppRoutes.newChat,
      chat: _chats,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
    'new_chat_not_found': const ScreenScene(
      location: AppRoutes.newChat,
      chat: _chats,
      arrange: _findNobody,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
    'conversation': const ScreenScene(
      location: '/conversations/c-1',
      chat: _chats,
      type: _typeMessage,
      views: criticalFieldViews,
    ),
    // The four lines under the message box.
    'conversation_unreadable': const ScreenScene(
      location: '/conversations/c-1',
      chat: _unreadable,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
    'conversation_send_unanswered': const ScreenScene(
      location: '/conversations/c-1',
      chat: _sendUnanswered,
      arrange: _sendMessage,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
    'conversation_not_saved': const ScreenScene(
      location: '/conversations/c-1',
      chat: _notSaved,
      arrange: _typeAndWait,
      type: _typeMessage,
      views: [
        ScreenView.phone,
        ScreenView.smallText200,
        ScreenView.smallKeyboard,
      ],
    ),
    'conversation_too_long_to_keep': const ScreenScene(
      location: '/conversations/c-1',
      chat: _tooLong,
      arrange: _typeTooMuch,
    ),
    'chat_options': const ScreenScene(
      location: '/conversations/c-1',
      chat: _chats,
      arrange: _openOptions,
      views: criticalViews,
    ),
    'chat_info': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _chats,
      views: criticalViews,
    ),
    'chat_info_no_date': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _noDate,
    ),
    'chat_info_long_name': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _longName,
      views: [ScreenView.smallText200],
    ),
    // Reporting the person: the rows, the steps and the two answers.
    'chat_options_report': const ScreenScene(
      location: '/conversations/c-1',
      chat: _mayReport,
      arrange: _openOptions,
      views: criticalViews,
    ),
    'chat_info_report': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _mayReport,
      views: criticalViews,
    ),
    'report_reasons': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _mayReport,
      arrange: _chooseReason,
      views: criticalViews,
    ),
    'report_explained': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _mayReport,
      arrange: _toExplanation,
      views: criticalViews,
    ),
    'report_not_confirmed': ScreenScene(
      location: '/conversations/c-1/info',
      chat: _mayReport,
      arrange: _sendReport,
      views: criticalViews,
      overrides: () =>
          _answers(const ChatReportNotConfirmed(ChatReportProblem.unclear)),
    ),
    'report_sent_blocked': ScreenScene(
      location: '/conversations/c-1/info',
      chat: _mayReport,
      arrange: _sendReport,
      views: criticalViews,
      overrides: () => _answers(const ChatReportSent(blocked: true)),
    ),
    'report_sent_not_blocked': ScreenScene(
      location: '/conversations/c-1/info',
      chat: _mayReport,
      arrange: _sendReport,
      views: criticalViews,
      overrides: () => _answers(const ChatReportSent(blocked: false)),
    ),
    // The other person deleted their account.
    'chats_deleted': const ScreenScene(chat: _deleted),
    'conversation_deleted': const ScreenScene(
      location: '/conversations/c-1',
      chat: _deleted,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
    'chat_info_deleted': const ScreenScene(
      location: '/conversations/c-1/info',
      chat: _deleted,
      views: [ScreenView.phone, ScreenView.smallText200],
    ),
  });
}

Future<void> _openOptions(WidgetTester tester) =>
    tester.tap(find.byTooltip('More chat options'));

Future<void> _press(WidgetTester tester, String text) async {
  await tester.ensureVisible(find.text(text));
  await tester.pumpAndSettle();
  await tester.tap(find.text(text));
  await tester.pumpAndSettle();
}

Future<void> _chooseReason(WidgetTester tester) async {
  await _press(tester, 'Report this person');
  await _press(tester, 'Insults or harassment');
}

Future<void> _toExplanation(WidgetTester tester) async {
  await _chooseReason(tester);
  await _press(tester, 'Continue');
}

Future<void> _sendReport(WidgetTester tester) async {
  await _toExplanation(tester);
  await _press(tester, 'Report and block');
}

List<Override> _answers(ChatReportResult answer) => [
  contactsRepositoryProvider.overrideWithValue(
    FakeContactsRepository()..reportAnswer = answer,
  ),
];

FakeChatRepository _mayReport() => FakeChatRepository()
  ..myHandle = 'meera'
  ..conversations = [
    conversation(
      peerHandle: 'asha',
      startedAt: sampleTime(18, 20, month: 9, day: 27),
      contact: mayReport,
    ),
  ];

Future<void> _findRohan(WidgetTester tester) => _find(tester, 'rohan');

Future<void> _findNobody(WidgetTester tester) => _find(tester, 'nobody');

Future<void> _find(WidgetTester tester, String handle) async {
  await tester.enterText(find.byType(TextField), handle);
  // Past the pause the search waits for before it asks.
  await tester.pump(const Duration(seconds: 1));
}

Future<void> _typeMessage(WidgetTester tester) =>
    tester.enterText(find.byType(TextField), 'On my way');

/// Past the pause the box waits for before it saves.
Future<void> _typeAndWait(WidgetTester tester) async {
  await _typeMessage(tester);
  await tester.pump(const Duration(seconds: 1));
}

Future<void> _typeTooMuch(WidgetTester tester) async {
  await tester.enterText(find.byType(TextField), 'We walk home. ' * 5000);
  await tester.pump(const Duration(seconds: 1));
}

Future<void> _sendMessage(WidgetTester tester) async {
  await _typeMessage(tester);
  await tester.pump();
  await tester.tap(find.byTooltip('Send'));
}

const _storageFailure = RelayFailure(RelayErrorCode.storage);

FakeChatRepository _unreadable() =>
    _chats()..failures['openDraft'] = _storageFailure;

FakeChatRepository _sendUnanswered() =>
    _chats()..sendAnswers.add(const DraftSendUnknown());

FakeChatRepository _notSaved() =>
    _chats()..failures['saveDraft'] = _storageFailure;

FakeChatRepository _tooLong() =>
    _chats()..saveAnswers.add(DraftSaveResult.tooLong);

/// Unsent text in two chats, between one with unread messages, which go first,
/// and one without a draft.
FakeChatRepository _drafts() => FakeChatRepository()
  ..myHandle = 'meera'
  ..drafts.addAll({
    'c-2': 'I will bring the tickets, so you only have to come',
    'c-3': 'Yes',
  })
  ..conversations = [
    conversation(
      peerHandle: 'asha',
      preview: 'Meet at the gate at five',
      unread: 2,
      at: sampleTime(11, 2),
    ),
    conversation(id: 'c-2', peerHandle: 'rohan', at: sampleTime(10, 20)),
    conversation(
      id: 'c-3',
      peerHandle: 'wilhelmina_montgomery_waterhouse',
      at: sampleTime(10, 5),
    ),
    conversation(
      id: 'c-4',
      peerHandle: 'reena',
      preview: 'Thanks a lot!',
      at: sampleTime(9, 15, month: 11, day: 28),
    ),
  ];

FakeChatRepository _noChats() => FakeChatRepository()
  ..myHandle = 'meera'
  ..conversations = [];

/// The longest username, which the info page shows whole.
FakeChatRepository _longName() => FakeChatRepository()
  ..conversations = [
    conversation(
      peerHandle: 'wilhelmina_montgomery_waterhouse',
      startedAt: sampleTime(18, 20, month: 9, day: 27),
    ),
  ];

/// A chat whose start this phone has not learned yet.
FakeChatRepository _noDate() =>
    FakeChatRepository()..conversations = [conversation(peerHandle: 'asha')];

/// A chat with a deleted account, above one with a live person.
FakeChatRepository _deleted() => FakeChatRepository()
  ..myHandle = 'meera'
  ..conversations = [
    conversation(
      peerHandle: 'placeholder',
      peerDeleted: true,
      preview: null,
      kind: PreviewKind.parked,
      lastSequence: 2,
      lastRead: 2,
      at: sampleTime(11, 2),
      startedAt: sampleTime(18, 20, month: 9, day: 27),
    ),
    conversation(
      id: 'c-2',
      peerHandle: 'rohan',
      preview: 'See you tomorrow then',
      at: sampleTime(10, 20),
    ),
  ]
  ..messages = {
    'c-1': [
      message(
        id: 'm-2',
        mine: false,
        text: null,
        parked: true,
        sequence: 2,
        at: sampleTime(11, 2),
      ),
      message(
        id: 'm-1',
        text: 'Are you coming on Saturday?',
        status: ChatMessageStatus.read,
        sequence: 1,
        at: sampleTime(10, 44),
      ),
    ],
  };

FakeChatRepository _chats() => FakeChatRepository()
  ..myHandle = 'meera'
  ..knownHandles = {'asha', 'rohan'}
  ..conversations = [
    conversation(
      peerHandle: 'asha',
      preview: 'Meet at the gate at five, then we walk to the field together',
      unread: 2,
      lastSequence: 6,
      lastRead: 3,
      at: sampleTime(11, 2),
      startedAt: sampleTime(18, 20, month: 9, day: 27),
    ),
    conversation(
      id: 'c-2',
      peerHandle: 'rohan',
      preview: 'See you tomorrow then',
      kind: PreviewKind.self,
      at: sampleTime(10, 20),
    ),
    conversation(
      id: 'c-3',
      peerHandle: 'jaya_dev',
      preview: 'I will bring the tickets',
      kind: PreviewKind.self,
      state: PreviewState.pending,
      at: sampleTime(10, 5),
    ),
    conversation(
      id: 'c-4',
      peerHandle: 'anil_s',
      preview: 'Can you call me?',
      kind: PreviewKind.self,
      state: PreviewState.failed,
      at: sampleTime(18, 30, day: 7),
    ),
    conversation(
      id: 'c-5',
      peerHandle: 'mira',
      preview: null,
      kind: PreviewKind.parked,
      at: sampleTime(16, 0, day: 6),
    ),
    conversation(
      id: 'c-6',
      peerHandle: 'reena',
      preview: 'Thanks a lot!',
      at: sampleTime(9, 15, month: 11, day: 28),
    ),
  ]
  ..messages = {
    'c-1': [
      message(
        id: 'm-7',
        text: 'Can Rohan come too?',
        status: ChatMessageStatus.failed,
        at: sampleTime(11, 4),
      ),
      message(
        id: 'm-6',
        text: 'See you there',
        status: ChatMessageStatus.delivered,
        sequence: 6,
        at: sampleTime(11, 3),
      ),
      message(
        id: 'm-5',
        mine: false,
        text: 'Meet at the gate at five, then we walk to the field together',
        sequence: 5,
        at: sampleTime(11, 2),
      ),
      message(
        id: 'm-4',
        mine: false,
        text: 'Perfect',
        sequence: 4,
        at: sampleTime(11, 2),
      ),
      message(
        id: 'm-3',
        text: 'I can also bring the ball and two bottles of water',
        status: ChatMessageStatus.read,
        sequence: 3,
        at: sampleTime(10, 44),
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
