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
        ),
      ),
      const ReminderFinishedCard(reminderId: 'r', text: 'Milk'),
    );
  });
}
