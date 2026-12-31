import '../../../bridge/generated/api/together.dart' as bridge_together;
import '../domain/message_card.dart';

/// The app's card for the engine's; null for a message without one.
MessageCard? mapMessageCard(bridge_together.MessageCard? card) {
  if (card == null) return null;
  return switch (card.kind) {
    bridge_together.MessageCardKind.campfire => PuzzleCard(
      puzzleId: card.id,
      seconds: card.seconds,
      hints: card.hints,
    ),
    bridge_together.MessageCardKind.reminder => SharedReminderCard(
      reminderId: card.id,
      text: card.text,
      dueAt: DateTime.fromMillisecondsSinceEpoch(card.dueAt.toInt() * 1000),
    ),
    bridge_together.MessageCardKind.reminderDone => ReminderFinishedCard(
      reminderId: card.id,
      text: card.text,
    ),
    bridge_together.MessageCardKind.pick => switch (card.choice) {
      final choice? => PickCard(
        day: card.id,
        choice: switch (choice) {
          bridge_together.FiresideChoice.first => PickChoice.first,
          bridge_together.FiresideChoice.second => PickChoice.second,
        },
      ),
      null => null,
    },
  };
}
