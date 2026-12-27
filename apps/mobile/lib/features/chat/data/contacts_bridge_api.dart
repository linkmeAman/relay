import '../../../bridge/generated/api/chat.dart' as bridge_chat;

/// Seam over the generated contact calls, so the contacts repository can be
/// tested without `RustLib` (UIA-015, UIA-018).
abstract class ContactsBridgeApi {
  /// Completes only once the server confirmed the change and, with a
  /// [conversationId], the phone stored that chat's new state (ADR-063).
  Future<void> setBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  });

  /// Sends one report; the status says what the server answered (ADR-072).
  Future<bridge_chat.ChatReportResult> report({
    required String conversationId,
    required bridge_chat.ChatReportReason reason,
  });

  Future<bridge_chat.BlockedPeoplePageV2> blockedPeople({String? cursor});
}

/// Default [ContactsBridgeApi] over the generated `flutter_rust_bridge`
/// functions.
class FrbContactsBridgeApi implements ContactsBridgeApi {
  const FrbContactsBridgeApi();

  @override
  Future<void> setBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  }) {
    return bridge_chat.chatSetBlocked(
      userId: userId,
      conversationId: conversationId,
      blocked: blocked,
    );
  }

  @override
  Future<bridge_chat.ChatReportResult> report({
    required String conversationId,
    required bridge_chat.ChatReportReason reason,
  }) {
    return bridge_chat.chatReport(
      conversationId: conversationId,
      reason: reason,
    );
  }

  @override
  Future<bridge_chat.BlockedPeoplePageV2> blockedPeople({String? cursor}) {
    return bridge_chat.chatBlockedPeopleV2(cursor: cursor);
  }
}
