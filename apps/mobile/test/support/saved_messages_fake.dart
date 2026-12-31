import 'dart:async';

import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/domain/saved_message.dart';

class FakeSavedMessagesRepository implements SavedMessagesRepository {
  final items = <SavedMessage>[];
  final unavailable = <UnavailableSavedMessage>[];
  final history = <String, MessageWindow>{};
  final changes = StreamController<void>.broadcast(sync: true);
  Completer<void>? saveGate;
  Completer<void>? unsaveGate;
  final removedItems = <String, SavedMessage>{};
  Completer<void>? loadGate;
  int saveCalls = 0;
  int unsaveCalls = 0;
  SaveMessageResult saveResult = SaveMessageResult.saved;

  @override
  Stream<void> watchChanges() => changes.stream;

  @override
  Future<SavedMessages> savedMessages({
    String? conversationId,
    String? query,
  }) async {
    return SavedMessages(
      items: items
          .where(
            (item) =>
                (conversationId == null ||
                    item.conversationId == conversationId) &&
                (query == null ||
                    item.text.toLowerCase().contains(query.toLowerCase())),
          )
          .toList(),
      unavailable: unavailable
          .where(
            (item) =>
                conversationId == null || item.conversationId == conversationId,
          )
          .toList(),
    );
  }

  @override
  Future<SaveMessageResult> saveMessage(
    String conversationId,
    String messageId,
  ) async {
    saveCalls++;
    await saveGate?.future;
    if (saveResult == SaveMessageResult.saved &&
        removedItems.containsKey(messageId)) {
      items.insert(0, removedItems.remove(messageId)!);
      changes.add(null);
    }
    return saveResult;
  }

  @override
  Future<void> unsaveMessage(String messageId) async {
    unsaveCalls++;
    await unsaveGate?.future;
    for (final item in items.where((item) => item.messageId == messageId)) {
      removedItems[messageId] = item;
    }
    items.removeWhere((item) => item.messageId == messageId);
    unavailable.removeWhere((item) => item.messageId == messageId);
    changes.add(null);
  }

  final loadResults = <String, LoadSavedMessageResult>{};
  final loadFailures = <String>{};
  final loadCalls = <String>[];
  final cancelledLoads = <String>[];
  Completer<void>? historyGate;
  int historyCalls = 0;

  @override
  Future<LoadSavedMessageResult> loadSavedMessage(
    String conversationId,
    String messageId,
    Future<void> cancelled,
  ) async {
    loadCalls.add(messageId);
    if (loadGate != null) {
      final wasCancelled = await Future.any([
        loadGate!.future.then((_) => false),
        cancelled.then((_) => true),
      ]);
      if (wasCancelled) {
        cancelledLoads.add(messageId);
        return LoadSavedMessageResult.gone;
      }
    }
    if (loadFailures.contains(messageId)) throw StateError('load failed');
    return loadResults[messageId] ?? LoadSavedMessageResult.gone;
  }

  @override
  Future<MessageWindow?> messagesBackTo(
    String conversationId,
    String messageId,
  ) async {
    historyCalls++;
    final snapshot = history[messageId];
    await historyGate?.future;
    return snapshot;
  }
}
