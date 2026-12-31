import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/together/together_extras.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/domain/message_card.dart';
import 'package:relay/features/chat/presentation/chat_extras.dart';

import '../../../../support/campfire_app.dart';
import '../../../../support/chat_fakes.dart';
import '../../../../support/fireside_fakes.dart';
import '../../../../support/screen_goldens.dart';

/// Golden cases for the three fireside question states (UID-040; Linux renders
/// the PNG files).
void main() {
  screenGoldens({
    'fireside_theirs': ScreenScene(
      location: '/conversations/c-1',
      chat: _theirsChat,
      views: criticalViews,
      overrides: () => _overrides(
        FakeFiresideRepository()
          ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second),
      ),
    ),
    'fireside_both': ScreenScene(
      location: '/conversations/c-1',
      chat: _bothChat,
      views: criticalViews,
      overrides: () => _overrides(
        FakeFiresideRepository()..setAnswers(
          'c-1',
          '2026-12-30',
          mine: FiresidePick.first,
          theirs: FiresidePick.first,
        ),
      ),
    ),
    'fireside_sheet': ScreenScene(
      location: '/conversations/c-1',
      chat: _sheetChat,
      arrange: (tester) async {
        await tester.tap(find.byTooltip('Add'));
        await tester.pumpAndSettle();
        final item = find.text('Fireside question');
        await tester.ensureVisible(item);
        await tester.tap(item);
        await tester.pumpAndSettle();
      },
      views: criticalViews,
      overrides: () => _overrides(FakeFiresideRepository()),
    ),
  });
}

List<Override> _overrides(FakeFiresideRepository fireside) => [
  ...campfireOverrides(FakeCampfireRepository()),
  ...firesideOverrides(fireside, includeClock: false),
  chatExtrasProvider.overrideWithValue(const TogetherExtras(reminders: false)),
];

FakeChatRepository _theirsChat() => FakeChatRepository()
  ..myHandle = 'meera'
  ..messages = {
    'c-1': [
      ChatMessage(
        id: 'm-1',
        clientMessageId: 'm-1-client',
        conversationId: 'c-1',
        senderIsMe: false,
        text:
            'Fireside question 2026-12-31: Mountains or sea? I choose sea.\n'
            '[relay campfire-pick 1 2026-12-31 b]',
        sentAt: sampleTime(18, 4),
        sequence: 1,
        card: const PickCard(day: '2026-12-31', choice: PickChoice.second),
      ),
    ],
  };

FakeChatRepository _bothChat() => FakeChatRepository()
  ..myHandle = 'meera'
  ..messages = {
    'c-1': [
      ChatMessage(
        id: 'm-2',
        clientMessageId: 'm-2-client',
        conversationId: 'c-1',
        senderIsMe: false,
        text:
            'Fireside question 2026-12-30: Tea or coffee? I choose tea.\n'
            '[relay campfire-pick 1 2026-12-30 a]',
        sentAt: sampleTime(20, 15),
        sequence: 2,
        card: const PickCard(day: '2026-12-30', choice: PickChoice.first),
      ),
      ChatMessage(
        id: 'm-1',
        clientMessageId: 'm-1-client',
        conversationId: 'c-1',
        senderIsMe: true,
        text:
            'Fireside question 2026-12-30: Tea or coffee? I choose tea.\n'
            '[relay campfire-pick 1 2026-12-30 a]',
        sentAt: sampleTime(20, 10),
        status: ChatMessageStatus.read,
        sequence: 1,
        card: const PickCard(day: '2026-12-30', choice: PickChoice.first),
      ),
    ],
  };

FakeChatRepository _sheetChat() => FakeChatRepository()..myHandle = 'meera';
