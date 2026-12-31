import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../../../bridge/generated/api/together.dart' as bridge;

/// Seam over the generated reminder calls, so the repository can be tested
/// without `RustLib` (UIA-015). Times are unix seconds.
abstract class RemindersBridgeApi {
  Future<List<bridge.ReminderEntry>> list();

  Future<bridge.ReminderAddResult> add({
    required String text,
    required int dueAt,
    required int offsetMinutes,
    required String? conversationId,
    required bool shared,
  });

  Future<bridge.ReminderResult> accept({
    required String id,
    required String text,
    required int dueAt,
    required int offsetMinutes,
    required String conversationId,
  });

  Future<bridge.ReminderResult> move({
    required String id,
    required int dueAt,
    required int offsetMinutes,
  });

  Future<void> done(String id);

  Future<void> delete(String id);

  /// Looks in one chat, or in all, whether a shared reminder was done there.
  Future<bool> refresh(String? conversationId);

  /// What changes in the chats.
  Stream<bridge_chat.ChatChangeEvent> changes();
}

class FrbRemindersBridgeApi implements RemindersBridgeApi {
  const FrbRemindersBridgeApi();

  @override
  Future<List<bridge.ReminderEntry>> list() => bridge.reminderList();

  @override
  Future<bridge.ReminderAddResult> add({
    required String text,
    required int dueAt,
    required int offsetMinutes,
    required String? conversationId,
    required bool shared,
  }) => bridge.reminderAdd(
    text: text,
    dueAt: dueAt,
    offsetMinutes: offsetMinutes,
    conversationId: conversationId,
    shared: shared,
  );

  @override
  Future<bridge.ReminderResult> accept({
    required String id,
    required String text,
    required int dueAt,
    required int offsetMinutes,
    required String conversationId,
  }) => bridge.reminderAccept(
    id: id,
    text: text,
    dueAt: dueAt,
    offsetMinutes: offsetMinutes,
    conversationId: conversationId,
  );

  @override
  Future<bridge.ReminderResult> move({
    required String id,
    required int dueAt,
    required int offsetMinutes,
  }) => bridge.reminderMove(id: id, dueAt: dueAt, offsetMinutes: offsetMinutes);

  @override
  Future<void> done(String id) => bridge.reminderDone(id: id);

  @override
  Future<void> delete(String id) => bridge.reminderDelete(id: id);

  @override
  Future<bool> refresh(String? conversationId) =>
      bridge.reminderRefresh(conversationId: conversationId);

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() =>
      bridge_chat.chatChangesStream();
}
