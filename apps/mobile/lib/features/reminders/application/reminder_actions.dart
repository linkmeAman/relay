import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/reminders_repository.dart';
import '../domain/reminder_models.dart';
import '../domain/reminder_text.dart';
import 'reminders_providers.dart';

/// Changes reminders. The state holds the ids that are being changed.
///
/// Every change throws what went wrong, and returns false when the same
/// reminder was being changed already, so that a double tap counts once.
final reminderActionsProvider =
    NotifierProvider.autoDispose<ReminderActions, Set<String>>(
      ReminderActions.new,
    );

class ReminderActions extends Notifier<Set<String>> {
  @override
  Set<String> build() => const {};

  /// Adds a reminder. [text] is cleaned first.
  Future<Reminder> add({
    required String text,
    required DateTime dueAt,
    ReminderChat? chat,
    bool shared = false,
  }) async {
    final cleaned = cleanReminderText(text);
    final problem = reminderTextProblem(cleaned);
    if (problem != null) throw ReminderFailure(problem);
    _checkTime(dueAt);
    return ref
        .read(remindersRepositoryProvider)
        .add(
          text: cleaned,
          dueAt: dueAt,
          conversationId: chat?.conversationId,
          shared: shared,
        );
  }

  Future<bool> accept(ReminderOffer offer) =>
      _change(offer.id, (repository) => repository.accept(offer));

  Future<bool> move(String id, DateTime dueAt) => _change(id, (repository) {
    _checkTime(dueAt);
    return repository.move(id, dueAt);
  });

  Future<bool> done(String id) =>
      _change(id, (repository) => repository.done(id));

  Future<bool> delete(String id) =>
      _change(id, (repository) => repository.delete(id));

  void _checkTime(DateTime dueAt) {
    if (!dueAt.isAfter(ref.read(reminderClockProvider)())) {
      throw const ReminderFailure(ReminderProblem.timePast);
    }
  }

  Future<bool> _change(
    String id,
    Future<void> Function(RemindersRepository repository) change,
  ) async {
    if (state.contains(id)) return false;
    final repository = ref.read(remindersRepositoryProvider);
    state = {...state, id};
    try {
      await change(repository);
      return true;
    } finally {
      if (ref.mounted) state = {...state}..remove(id);
    }
  }
}
