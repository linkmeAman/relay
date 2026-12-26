/// A chat's unsent text, handed to its only owner (ADR-061).
class OpenedDraft {
  const OpenedDraft({
    required this.ticket,
    required this.text,
    required this.sendId,
  });

  /// Names the owner; goes with every later save and send.
  final BigInt ticket;

  /// The stored text exactly as typed; empty when there is none.
  final String text;

  /// The id for every attempt to send this text, until an answer names another.
  final String sendId;
}

/// What became of a save.
enum DraftSaveResult {
  /// The text is stored, or removed if it was blank.
  saved,

  /// Too long to be kept; the version saved before stays. Tell the user.
  tooLong,

  /// No failure: the last send has no answer yet, so nothing was written.
  /// Repeat that send first, then save.
  sendUnanswered,

  /// The engine knows no owner of this chat, for example after a restart. Open
  /// again, keep the text in the box and ignore the one in the answer.
  notOpen,

  /// Another owner has opened this chat since. Stop, and don't open again.
  replaced,

  /// Signed out. Stop, and never repeat.
  sessionEnded,
}

/// What became of a send. Only [DraftSent] and [DraftNotSent] name an id for
/// the next send; after any other result [OpenedDraft.sendId] or the last id
/// named stays the one to use.
sealed class DraftSendResult {
  const DraftSendResult();
}

/// The message is stored, now or by an earlier attempt: take the sent part out
/// of the box and save what is left.
final class DraftSent extends DraftSendResult {
  const DraftSent({required this.nextSendId, required this.draftKept});

  final String nextSendId;

  /// Some other saved text is still stored: save also when the box is empty.
  final bool draftKept;
}

/// Surely not sent, and the text stays: save it. Sending works again, with
/// [sendId].
final class DraftNotSent extends DraftSendResult {
  const DraftNotSent({required this.sendId});

  final String sendId;
}

/// The engine can't tell whether it was sent. Hold the box, and repeat the same
/// text with the same id. The engine refuses saves until then, so the save on
/// leaving is still allowed: it only tells the chat list.
final class DraftSendUnknown extends DraftSendResult {
  const DraftSendUnknown();
}

/// No answer came, for example because the engine stopped. Hold the box, and
/// repeat the same text with the same id. Unlike after [DraftSendUnknown] the
/// engine may know nothing of this send and would accept a save, which the
/// repeat could then remove: save NOTHING before the repeat, on leaving too.
/// After a new open the repeat is the first command.
final class DraftSendNoAnswer extends DraftSendResult {
  const DraftSendNoAnswer();
}

/// This call surely did nothing. After a first attempt that means not sent: the
/// text stays, saving is safe, and sending works again with the same id. After
/// [DraftSendUnknown] or [DraftSendNoAnswer] the earlier attempt is still
/// without an answer, and its rules go on.
final class DraftSendNotReached extends DraftSendResult {
  const DraftSendNotReached();
}

/// Blank, or too long to be sent. Nothing was done; the text stays.
final class DraftNotAccepted extends DraftSendResult {
  const DraftNotAccepted();
}

/// As [DraftSaveResult.notOpen]; nothing was done. If an earlier attempt is
/// still without an answer, its repeat is the first command after the open:
/// the new owner knows nothing of it, as after [DraftSendNoAnswer].
final class DraftSendNotOpen extends DraftSendResult {
  const DraftSendNotOpen();
}

/// As [DraftSaveResult.replaced]; nothing was done.
final class DraftSendReplaced extends DraftSendResult {
  const DraftSendReplaced();
}

/// As [DraftSaveResult.sessionEnded].
final class DraftSendSessionEnded extends DraftSendResult {
  const DraftSendSessionEnded();
}
