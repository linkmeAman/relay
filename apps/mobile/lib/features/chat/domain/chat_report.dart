/// Why somebody reports the person of a chat (ADR-072).
enum ChatReportReason { spam, harassment, underage, sexual, threat, other }

/// What a report of the person of a chat led to.
sealed class ChatReportResult {
  const ChatReportResult();
}

/// The server has the report.
final class ChatReportSent extends ChatReportResult {
  const ChatReportSent({required this.blocked});

  /// Whether the server says that the person is blocked now. Not so when the
  /// account no longer exists or can't be blocked.
  final bool blocked;

  @override
  bool operator ==(Object other) =>
      other is ChatReportSent && other.blocked == blocked;

  @override
  int get hashCode => blocked.hashCode;
}

/// The server has not confirmed the report.
final class ChatReportNotConfirmed extends ChatReportResult {
  const ChatReportNotConfirmed(this.problem);

  final ChatReportProblem problem;

  @override
  bool operator ==(Object other) =>
      other is ChatReportNotConfirmed && other.problem == problem;

  @override
  int get hashCode => problem.hashCode;
}

enum ChatReportProblem {
  /// Nobody knows whether it arrived: no connection, or no usable answer. A
  /// second one does no harm.
  unclear,

  /// Too many reports of this account for now.
  tooMany,

  /// The server doesn't know the chat any more, so trying again leads nowhere.
  chatGone,

  sessionEnded,

  /// It certainly did not arrive, for any other reason.
  refused,
}
