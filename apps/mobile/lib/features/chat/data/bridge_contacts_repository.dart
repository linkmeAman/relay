import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../domain/chat_report.dart';
import 'bridge_chat_repository.dart';
import 'contacts_bridge_api.dart';
import 'contacts_repository.dart';

/// Bridge-backed [ContactsRepository] (UIA-015, UIA-018, ADR-063).
///
/// The contact calls belong to the engine's chat service, so they go through
/// the account's chat repository: it alone configures that service, repeats a
/// call after a restart, maps errors, and drops what arrives after the account
/// has ended.
class BridgeContactsRepository implements ContactsRepository {
  const BridgeContactsRepository(
    this._chats, {
    this._api = const FrbContactsBridgeApi(),
  });

  final BridgeChatRepository _chats;
  final ContactsBridgeApi _api;

  @override
  Future<void> setBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  }) {
    return _chats.runForAccount(
      () => _api.setBlocked(
        userId: userId,
        conversationId: conversationId,
        blocked: blocked,
      ),
    );
  }

  @override
  Future<ChatReportResult> reportPerson({
    required String conversationId,
    required ChatReportReason reason,
  }) async {
    final answer = await _chats.runForAccount(
      () => _api.report(
        conversationId: conversationId,
        reason: switch (reason) {
          ChatReportReason.spam => bridge_chat.ChatReportReason.spam,
          ChatReportReason.harassment =>
            bridge_chat.ChatReportReason.harassment,
          ChatReportReason.underage => bridge_chat.ChatReportReason.underage,
          ChatReportReason.sexual => bridge_chat.ChatReportReason.sexual,
          ChatReportReason.threat => bridge_chat.ChatReportReason.threat,
          ChatReportReason.other => bridge_chat.ChatReportReason.other,
        },
      ),
    );
    return switch (answer.status) {
      bridge_chat.ChatReportStatus.sent => ChatReportSent(
        blocked: answer.blocked,
      ),
      bridge_chat.ChatReportStatus.unclear => const ChatReportNotConfirmed(
        ChatReportProblem.unclear,
      ),
      bridge_chat.ChatReportStatus.limitReached => const ChatReportNotConfirmed(
        ChatReportProblem.tooMany,
      ),
      bridge_chat.ChatReportStatus.notAvailable => const ChatReportNotConfirmed(
        ChatReportProblem.chatGone,
      ),
      bridge_chat.ChatReportStatus.refused => const ChatReportNotConfirmed(
        ChatReportProblem.refused,
      ),
    };
  }

  @override
  Future<BlockedPeoplePage> blockedPeople({String? cursor}) async {
    final page = await _chats.runForAccount(
      () => _api.blockedPeople(cursor: cursor),
    );
    return BlockedPeoplePage(
      people: [
        for (final person in page.people)
          BlockedPerson(
            userId: person.userId,
            handle: person.handle,
            nameHidden: person.nameHidden,
          ),
      ],
      nextCursor: page.nextCursor,
    );
  }
}
