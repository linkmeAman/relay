import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api/together.dart' as bridge;
import 'package:relay/features/chat/data/message_card_mapper.dart';
import 'package:relay/features/chat/domain/message_card.dart';

void main() {
  test('maps reminder cards', () {
    expect(mapMessageCard(null), isNull);
    expect(
      mapMessageCard(
        const bridge.MessageCard(
          kind: bridge.MessageCardKind.reminder,
          id: 'r',
          text: 'Milk',
          dueAt: 100,
          seconds: 0,
          hints: 0,
        ),
      ),
      SharedReminderCard(
        reminderId: 'r',
        text: 'Milk',
        dueAt: DateTime.fromMillisecondsSinceEpoch(100000),
      ),
    );
    expect(
      mapMessageCard(
        const bridge.MessageCard(
          kind: bridge.MessageCardKind.reminderDone,
          id: 'r',
          text: 'Milk',
          dueAt: 0,
          seconds: 0,
          hints: 0,
        ),
      ),
      const ReminderFinishedCard(reminderId: 'r', text: 'Milk'),
    );
  });
  test('maps Campfire cards', () {
    expect(
      mapMessageCard(
        const bridge.MessageCard(
          kind: bridge.MessageCardKind.campfire,
          id: 'd-2026-12-31',
          text: '',
          dueAt: 0,
          seconds: 222,
          hints: 1,
        ),
      ),
      const PuzzleCard(puzzleId: 'd-2026-12-31', seconds: 222, hints: 1),
    );
  });

  test('maps Pick cards and ignores pick without choice', () {
    expect(mapMessageCard(null), isNull);

    final first = mapMessageCard(
      const bridge.MessageCard(
        kind: bridge.MessageCardKind.pick,
        id: '2026-12-31',
        text: '',
        dueAt: 0,
        seconds: 0,
        hints: 0,
        choice: bridge.FiresideChoice.first,
      ),
    );
    expect(first, const PickCard(day: '2026-12-31', choice: PickChoice.first));
    expect(
      first.hashCode,
      const PickCard(day: '2026-12-31', choice: PickChoice.first).hashCode,
    );

    final second = mapMessageCard(
      const bridge.MessageCard(
        kind: bridge.MessageCardKind.pick,
        id: '2026-12-30',
        text: '',
        dueAt: 0,
        seconds: 0,
        hints: 0,
        choice: bridge.FiresideChoice.second,
      ),
    );
    expect(
      second,
      const PickCard(day: '2026-12-30', choice: PickChoice.second),
    );

    final missingChoice = mapMessageCard(
      const bridge.MessageCard(
        kind: bridge.MessageCardKind.pick,
        id: '2026-12-31',
        text: '',
        dueAt: 0,
        seconds: 0,
        hints: 0,
      ),
    );
    expect(missingChoice, isNull);
  });
}
