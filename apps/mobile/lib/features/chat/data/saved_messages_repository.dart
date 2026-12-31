import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/saved_message.dart';
import 'chat_models.dart';

/// The engine owns these entries; no message text is copied by the app.
abstract class SavedMessagesRepository {
  /// Emits when saved messages or their availability change.
  Stream<void> watchChanges();

  /// Newest saved first, at most 500; unavailable entries have no text.
  Future<SavedMessages> savedMessages({String? conversationId, String? query});

  /// Saving again keeps the original saved time; the limit includes entries
  /// that cannot be shown.
  Future<SaveMessageResult> saveMessage(
    String conversationId,
    String messageId,
  );

  /// Removes even an unavailable entry; removing it again is harmless.
  Future<void> unsaveMessage(String messageId);

  /// Fetches older history until this entry is available or known to be gone.
  /// Stop the active request and further paging when [cancelled] completes.
  Future<LoadSavedMessageResult> loadSavedMessage(
    String conversationId,
    String messageId,
    Future<void> cancelled,
  );

  /// Includes all messages from the target through the newest, plus up to 20
  /// older messages. Null means the target is not available on this phone.
  Future<MessageWindow?> messagesBackTo(
    String conversationId,
    String messageId,
  );
}

final savedMessagesRepositoryProvider = Provider<SavedMessagesRepository>(
  (ref) => throw UnimplementedError('SavedMessagesRepository is not connected'),
);

/// Whether people can save messages; the entries and marks follow it.
final savedMessagesAvailableProvider = Provider<bool>((ref) => true);
