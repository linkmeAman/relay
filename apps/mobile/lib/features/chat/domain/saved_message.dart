/// A saved text message available on this phone (ADR-080).
class SavedMessage {
  const SavedMessage({
    required this.messageId,
    required this.conversationId,
    required this.senderIsMe,
    required this.text,
    required this.sentAt,
    required this.savedAt,
    this.peerName,
    this.peerDeleted = false,
  });

  final String messageId;
  final String conversationId;
  final String? peerName;

  /// The person deleted the account; the page then never shows [peerName].
  final bool peerDeleted;
  final bool senderIsMe;
  final String text;
  final DateTime sentAt;
  final DateTime savedAt;
}

/// A saved entry whose message cannot currently be shown.
class UnavailableSavedMessage {
  const UnavailableSavedMessage({
    required this.messageId,
    required this.conversationId,
    required this.savedAt,
  });

  final String messageId;
  final String conversationId;
  final DateTime savedAt;
}

class SavedMessages {
  const SavedMessages({required this.items, required this.unavailable});

  final List<SavedMessage> items;
  final List<UnavailableSavedMessage> unavailable;
}

enum SaveMessageResult { saved, full, notAvailable }

enum LoadSavedMessageResult { loaded, gone }
