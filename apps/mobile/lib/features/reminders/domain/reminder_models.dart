import 'package:flutter/foundation.dart';

/// The most reminders that can be open at once.
const int reminderOpenLimit = 100;

/// One reminder of the signed-in person, open or done.
@immutable
class Reminder {
  const Reminder({
    required this.id,
    required this.text,
    required this.dueAt,
    this.conversationId,
    this.peerHandle,
    this.shared = false,
    this.doneAt,
  });

  final String id;

  /// Never write it to a log (SEC-001).
  final String text;

  /// The moment itself: it stays the same when the clock or the zone changes.
  final DateTime dueAt;

  /// The chat it came from, or null.
  final String? conversationId;

  /// The other person of [conversationId], without the `@`.
  final String? peerHandle;

  /// Whether the other person of the chat got a card for it.
  final bool shared;

  /// When it was done, by either person; null while it is open.
  final DateTime? doneAt;

  bool get isDone => doneAt != null;

  @override
  bool operator ==(Object other) =>
      other is Reminder &&
      other.id == id &&
      other.text == text &&
      other.dueAt == dueAt &&
      other.conversationId == conversationId &&
      other.peerHandle == peerHandle &&
      other.shared == shared &&
      other.doneAt == doneAt;

  @override
  int get hashCode =>
      Object.hash(id, text, dueAt, conversationId, peerHandle, shared, doneAt);
}

/// A reminder as a card in a chat shows it. It belongs to nobody's list until
/// the person adds it.
@immutable
class ReminderOffer {
  const ReminderOffer({
    required this.id,
    required this.text,
    required this.dueAt,
    required this.conversationId,
  });

  final String id;
  final String text;
  final DateTime dueAt;
  final String conversationId;
}

/// The chat a new reminder is made in.
@immutable
class ReminderChat {
  const ReminderChat({
    required this.conversationId,
    required this.peerHandle,
    this.canShare = true,
  });

  final String conversationId;
  final String peerHandle;

  /// Whether a message can be sent there; not after a block.
  final bool canShare;
}

/// Why a reminder could not be added or changed.
enum ReminderProblem {
  /// [reminderOpenLimit] reminders are open already.
  full,
  textEmpty,
  textTooLong,
  timePast,

  /// The chat takes no message, so the other person can't get a card.
  cannotShare,
  other,
}

class ReminderFailure implements Exception {
  const ReminderFailure(this.problem);

  final ReminderProblem problem;

  @override
  String toString() => 'ReminderFailure(${problem.name})';
}
