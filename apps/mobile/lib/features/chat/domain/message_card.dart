import 'package:flutter/foundation.dart';

/// What the engine recognized in the text of a message (ADR-075). The text
/// itself stays: it is what copying, reporting and older apps use.
@immutable
sealed class MessageCard {
  const MessageCard();
}

/// A reminder for both people of the chat.
final class SharedReminderCard extends MessageCard {
  const SharedReminderCard({
    required this.reminderId,
    required this.text,
    required this.dueAt,
  });

  final String reminderId;

  /// Never write it to a log (SEC-001).
  final String text;
  final DateTime dueAt;

  @override
  bool operator ==(Object other) =>
      other is SharedReminderCard &&
      other.reminderId == reminderId &&
      other.text == text &&
      other.dueAt == dueAt;

  @override
  int get hashCode => Object.hash(reminderId, text, dueAt);
}

/// A shared reminder is done.
final class ReminderFinishedCard extends MessageCard {
  const ReminderFinishedCard({required this.reminderId, required this.text});

  final String reminderId;

  /// Never write it to a log (SEC-001).
  final String text;

  @override
  bool operator ==(Object other) =>
      other is ReminderFinishedCard &&
      other.reminderId == reminderId &&
      other.text == text;

  @override
  int get hashCode => Object.hash(reminderId, text);
}
