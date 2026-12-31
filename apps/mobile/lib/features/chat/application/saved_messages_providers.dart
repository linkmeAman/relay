import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/chat_repository.dart';
import '../data/saved_messages_repository.dart';
import '../domain/saved_message.dart';
import 'chat_items.dart';

export '../data/saved_messages_repository.dart'
    show savedMessagesAvailableProvider;
export '../domain/saved_message.dart';

/// One independently disposed list per filter and query. A changed query
/// creates a new provider, so a late answer cannot replace its result.
final savedMessagesReadProvider = StreamProvider.autoDispose
    .family<SavedMessages, ({String? conversationId, String? query})>((
      ref,
      filter,
    ) {
      ref.watch(chatRepositoryProvider);
      final repository = ref.watch(savedMessagesRepositoryProvider);
      return Stream<SavedMessages>.multi((controller) {
        var generation = 0;
        var closed = false;
        var reading = false;
        var pending = false;
        Timer? debounce;
        Timer? cooldown;

        // One read at a time, and at most one per 200 ms. A read that a change
        // overtakes still shows its result: in a busy chat the list would
        // otherwise never come. One more read follows it.
        Future<void> read() async {
          final current = generation;
          reading = true;
          pending = false;
          void next() {
            if (pending && !reading && cooldown == null && !closed) {
              unawaited(read());
            }
          }

          cooldown = Timer(const Duration(milliseconds: 200), () {
            cooldown = null;
            next();
          });
          try {
            final result = await repository.savedMessages(
              conversationId: filter.conversationId,
              query: filter.query,
            );
            if (!closed && current == generation) controller.add(result);
          } on Object catch (error, stack) {
            if (!closed && current == generation) {
              controller.addError(error, stack);
            }
          } finally {
            reading = false;
            next();
          }
        }

        final changes = repository.watchChanges().listen(
          (_) {
            // The first read of a search is still to come.
            if (debounce != null) return;
            if (reading || cooldown != null) {
              pending = true;
            } else {
              unawaited(read());
            }
          },
          onError: (Object error, StackTrace stack) {
            generation++;
            if (!closed) controller.addError(error, stack);
          },
        );
        if (filter.query != null && filter.query!.isNotEmpty) {
          debounce = Timer(const Duration(milliseconds: 250), () {
            debounce = null;
            unawaited(read());
          });
        } else {
          unawaited(read());
        }
        controller.onCancel = () async {
          closed = true;
          debounce?.cancel();
          cooldown?.cancel();
          await changes.cancel();
        };
      });
    }, retry: (_, _) => null);

/// Never expose the previous account's list while a new read is loading.
final savedMessagesProvider = Provider.autoDispose
    .family<
      AsyncValue<SavedMessages>,
      ({String? conversationId, String? query})
    >((ref, filter) {
      final value = ref.watch(savedMessagesReadProvider(filter));
      if (value.isLoading || value.retrying) return const AsyncLoading();
      return value;
    });

final savedMessageActionsProvider =
    NotifierProvider.autoDispose<SavedMessageActions, Set<String>>(
      SavedMessageActions.new,
    );

class SavedMessageActions extends Notifier<Set<String>> {
  int _generation = 0;

  @override
  Set<String> build() {
    ref.watch(chatRepositoryProvider);
    ref.watch(savedMessagesRepositoryProvider);
    _generation++;
    ref.onDispose(() => _generation++);
    return const {};
  }

  /// Null means this message is already being changed or the account changed.
  Future<SaveMessageResult?> save(
    String conversationId,
    String messageId,
  ) async {
    if (state.contains(messageId)) return null;
    final repository = ref.read(savedMessagesRepositoryProvider);
    final generation = _generation;
    final kept = ref.keepAlive();
    state = {...state, messageId};
    try {
      final result = await repository.saveMessage(conversationId, messageId);
      return ref.mounted && generation == _generation ? result : null;
    } on Object {
      if (!ref.mounted || generation != _generation) return null;
      rethrow;
    } finally {
      if (ref.mounted && generation == _generation) {
        state = {...state}..remove(messageId);
      }
      kept.close();
    }
  }

  /// False means this message is already being changed or the account changed.
  Future<bool> unsave(String messageId) async {
    if (state.contains(messageId)) return false;
    final repository = ref.read(savedMessagesRepositoryProvider);
    final generation = _generation;
    final kept = ref.keepAlive();
    state = {...state, messageId};
    try {
      await repository.unsaveMessage(messageId);
      return ref.mounted && generation == _generation;
    } on Object {
      if (!ref.mounted || generation != _generation) return false;
      rethrow;
    } finally {
      if (ref.mounted && generation == _generation) {
        state = {...state}..remove(messageId);
      }
      kept.close();
    }
  }
}

final savedMessagesOnlineProvider = StreamProvider.autoDispose<bool>(
  (ref) => ref
      .watch(chatRepositoryProvider)
      .watchConnection()
      .map((phase) => phase == ConnectionPhase.live),
  retry: (_, _) => null,
);

final savedMessageLoaderProvider = Provider.autoDispose<SavedMessageLoader>((
  ref,
) {
  ref.watch(chatRepositoryProvider);
  return SavedMessageLoader(ref.watch(savedMessagesRepositoryProvider));
});

class SavedMessageLoader {
  const SavedMessageLoader(this._repository);
  final SavedMessagesRepository _repository;

  Stream<void> watchChanges() => _repository.watchChanges();

  Future<List<MessageItem>?> messagesBackTo(
    String conversationId,
    String messageId,
  ) async {
    final window = await _repository.messagesBackTo(conversationId, messageId);
    return window?.messages.map(MessageItem.fromData).toList();
  }

  Future<LoadSavedMessageResult> load(
    String conversationId,
    String messageId,
    Future<void> cancelled,
  ) => _repository.loadSavedMessage(conversationId, messageId, cancelled);
}
