import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/reminder_models.dart';

/// The reminders of the signed-in account, kept by the Rust engine in its
/// encrypted database (ADR-021).
///
/// A change that is not possible throws a [ReminderFailure]; a failure of the
/// engine itself may also come as a `RelayFailure`.
abstract class RemindersRepository {
  /// Open and done ones, sorted by due time, and again after every change.
  Stream<List<Reminder>> watch();

  /// With [shared] it also sends the card to the chat [conversationId].
  Future<Reminder> add({
    required String text,
    required DateTime dueAt,
    String? conversationId,
    required bool shared,
  });

  /// Adds a reminder from a chat card. Adding it twice is harmless.
  Future<void> accept(ReminderOffer offer);

  Future<void> move(String id, DateTime dueAt);

  /// For a shared one it also tells the other person.
  Future<void> done(String id);

  /// Only from this person's own list.
  Future<void> delete(String id);
}

final remindersRepositoryProvider = Provider<RemindersRepository>(
  (ref) => throw StateError('RemindersRepository is provided by bootstrap'),
);
