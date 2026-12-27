import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/chat_report.dart';

/// Contacts actions and lists as the screens need them. The bootstrap binds the
/// bridge-backed implementation, one per account; this default stays a
/// placeholder so the provider can be read before composition and widget tests
/// can override it (UIA-015, UIA-020).
final contactsRepositoryProvider = Provider<ContactsRepository>(
  (ref) => const UnimplementedContactsRepository(),
);

/// One person currently blocked by the signed-in account (ADR-063).
class BlockedPerson {
  const BlockedPerson({
    required this.userId,
    required this.handle,
    this.nameHidden = false,
  });

  final String userId;
  final String handle;
  final bool nameHidden;

  @override
  bool operator ==(Object other) =>
      other is BlockedPerson &&
      other.userId == userId &&
      other.handle == handle &&
      other.nameHidden == nameHidden;

  @override
  int get hashCode => Object.hash(userId, handle, nameHidden);
}

/// One page of blocked people from `GET /v1/contacts/blocked` (ADR-063).
class BlockedPeoplePage {
  const BlockedPeoplePage({required this.people, this.nextCursor});

  final List<BlockedPerson> people;
  final String? nextCursor;
}

abstract class ContactsRepository {
  /// Blocks or unblocks [userId]. Resolves only once the server confirmed it
  /// and, when [conversationId] is present, the updated summary is stored.
  Future<void> setBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  });

  /// Reports, and so blocks, the other person of [conversationId] (ADR-072).
  /// The phone stores a block the server confirmed with the chat, as for
  /// [setBlocked].
  Future<ChatReportResult> reportPerson({
    required String conversationId,
    required ChatReportReason reason,
  });

  /// Fetches one page of people blocked by the signed-in account.
  Future<BlockedPeoplePage> blockedPeople({String? cursor});
}

/// The placeholder used until the engine is connected to the app.
class UnimplementedContactsRepository implements ContactsRepository {
  const UnimplementedContactsRepository();

  Never _unavailable() =>
      throw UnimplementedError('the contacts engine is not connected yet');

  @override
  Future<void> setBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  }) => _unavailable();

  @override
  Future<ChatReportResult> reportPerson({
    required String conversationId,
    required ChatReportReason reason,
  }) => _unavailable();

  @override
  Future<BlockedPeoplePage> blockedPeople({String? cursor}) => _unavailable();
}
