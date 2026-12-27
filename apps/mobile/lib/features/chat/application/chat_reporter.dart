import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/contacts_repository.dart';
import '../domain/chat_report.dart';

/// Reports the person of a chat (ADR-072). Bound to the account whose
/// repository it was read for: whoever reads it before the first question can't
/// send the answers for another account. It is kept, so that comparing two
/// tells whether the account has changed; it holds no state.
final chatReporterProvider = Provider<ChatReporter>(
  (ref) => ChatReporter(ref.watch(contactsRepositoryProvider)),
);

class ChatReporter {
  const ChatReporter(this._contacts);

  final ContactsRepository _contacts;

  /// Sends one report. What the chat shows never counts as an answer: the
  /// person may have been blocked before.
  Future<ChatReportResult> report(
    String conversationId,
    ChatReportReason reason,
  ) async {
    try {
      return await _contacts.reportPerson(
        conversationId: conversationId,
        reason: reason,
      );
    } on RelayFailure catch (failure) {
      return ChatReportNotConfirmed(switch (failure.code) {
        RelayErrorCode.unauthorized ||
        RelayErrorCode.tokenReused ||
        RelayErrorCode.notSignedIn => ChatReportProblem.sessionEnded,
        RelayErrorCode.network ||
        RelayErrorCode.internal ||
        RelayErrorCode.unknown => ChatReportProblem.unclear,
        RelayErrorCode.rateLimited => ChatReportProblem.tooMany,
        RelayErrorCode.notFound => ChatReportProblem.chatGone,
        _ => ChatReportProblem.refused,
      });
    } on Object {
      return const ChatReportNotConfirmed(ChatReportProblem.unclear);
    }
  }
}
