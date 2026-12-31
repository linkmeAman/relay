import 'package:flutter/foundation.dart';

/// What the engine recognized in the text of a message (ADR-075). The text
/// itself stays: it is what copying, reporting and older apps use.
@immutable
sealed class MessageCard {
  const MessageCard();
}

/// The sender solved a Campfire puzzle.
final class PuzzleCard extends MessageCard {
  const PuzzleCard({
    required this.puzzleId,
    required this.seconds,
    required this.hints,
  });

  final String puzzleId;
  final int seconds;
  final int hints;

  @override
  bool operator ==(Object other) =>
      other is PuzzleCard &&
      other.puzzleId == puzzleId &&
      other.seconds == seconds &&
      other.hints == hints;

  @override
  int get hashCode => Object.hash(puzzleId, seconds, hints);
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

/// One of the two choices of a fireside question.
enum PickChoice { first, second }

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

/// An answer to a daily fireside question.
final class PickCard extends MessageCard {
  const PickCard({required this.day, required this.choice});

  /// Calendar day (`YYYY-MM-DD`).
  final String day;
  final PickChoice choice;

  @override
  bool operator ==(Object other) =>
      other is PickCard && other.day == day && other.choice == choice;

  @override
  int get hashCode => Object.hash(day, choice);
}
