import '../../../bridge/generated/api/together.dart' as bridge_together;
import '../domain/message_card.dart';

/// The app's card for the engine's; null for a message that is shown as its text.
MessageCard? mapMessageCard(bridge_together.MessageCard? card) {
  if (card == null) return null;
  return switch (card.kind) {
    bridge_together.MessageCardKind.reminder => SharedReminderCard(
      reminderId: card.id,
      text: card.text,
      dueAt: DateTime.fromMillisecondsSinceEpoch(card.dueAt.toInt() * 1000),
    ),
    bridge_together.MessageCardKind.reminderDone => ReminderFinishedCard(
      reminderId: card.id,
      text: card.text,
    ),
    bridge_together.MessageCardKind.campfire ||
    bridge_together.MessageCardKind.pick => null,
  };
}
