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
