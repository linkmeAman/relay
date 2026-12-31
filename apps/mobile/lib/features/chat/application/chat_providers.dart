import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/chat_models.dart';
import '../data/chat_repository.dart';
import 'chat_items.dart';

export 'chat_items.dart';
export 'composer_controller.dart';

/// Riverpod's default retry, but none for a storage failure, which then shows
/// at once: the retries would hide it behind the loading state for about 38
/// seconds (UID-017).
Duration? retryUnlessStorage(int retryCount, Object error) =>
    error is RelayFailure && error.code == RelayErrorCode.storage
    ? null
    : ProviderContainer.defaultRetry(retryCount, error);

/// Conversations for the chat list, newest activity first. A storage failure
/// shows at once.
final conversationsProvider =
    StreamProvider.autoDispose<List<ConversationItem>>((ref) {
      final repository = ref.watch(chatRepositoryProvider);
      return repository.watchConversations().map(
        (items) => items.map(ConversationItem.fromData).toList(),
      );
    }, retry: retryUnlessStorage);

/// The loaded window of one conversation: its messages and whether the last
/// history read failed (UID-017, ADR-010). Invalidating it reads again.
final messageWindowProvider = StreamProvider.autoDispose
    .family<MessageWindowItems, String>((ref, conversationId) {
      final repository = ref.watch(chatRepositoryProvider);
      return repository
          .watchMessages(conversationId)
          .map(
            (window) => MessageWindowItems(
              items: window.messages.map(MessageItem.fromData).toList(),
              historyFailure: window.historyFailure,
            ),
          );
    });

/// Messages of one conversation, newest first (the list is reversed, UID-027).
final messagesProvider = Provider.autoDispose
    .family<AsyncValue<List<MessageItem>>, String>((ref, conversationId) {
      return ref
          .watch(messageWindowProvider(conversationId))
          .whenData((window) => window.items);
    });

/// Why the last history read of a chat failed, or null; the chat keeps
/// showing what it has and offers a retry (UID-017).
final historyFailureProvider = Provider.autoDispose
    .family<RelayFailure?, String>((ref, conversationId) {
      return ref.watch(
        messageWindowProvider(conversationId)
            .select((window) => window.value?.historyFailure),
      );
    });

/// The signed-in account's own handle from the engine cache; null until it
/// is known (`design/14` §0, ADR-031, UIA-028).
final myHandleProvider = StreamProvider.autoDispose<String?>((ref) {
  return ref.watch(chatRepositoryProvider).watchMyHandle();
});

/// One-time non-blocking storage recovery notice from the engine's
/// `open_outcome` (CE-025). Null when opened cleanly, unavailable, or dismissed.
final storageRecoveryProvider =
    NotifierProvider.autoDispose<
      StorageRecoveryController,
      StorageOpenOutcome?
    >(StorageRecoveryController.new);

class StorageRecoveryController extends Notifier<StorageOpenOutcome?> {
  bool _dismissed = false;
  int _generation = 0;

  @override
  StorageOpenOutcome? build() {
    _dismissed = false;
    final generation = ++_generation;
    ref.onDispose(() => _generation += 1);
    final repository = ref.watch(chatRepositoryProvider);
    unawaited(_load(repository, generation));
    return null;
  }

  Future<void> _load(ChatRepository repository, int generation) async {
    try {
      final outcome = await repository.openOutcome();
      if (!ref.mounted || _dismissed || generation != _generation) return;
      state = outcome.recovered ? outcome : null;
    } on Object {
      // Non-blocking notice: unavailable or failed storage is surfaced by the
      // primary screen state.
    }
  }

  /// Dismisses the recovery notice once acknowledged (CE-025).
  void dismiss() {
    _dismissed = true;
    state = null;
    try {
      ref.read(chatRepositoryProvider).dismissRecoveryNotice();
    } on UnimplementedError {
      // Nothing to acknowledge before the engine is wired.
    }
  }
}

/// Reset of a local database that cannot be opened, offered next to the
/// storage error (ADR-043, CE-025). It stays bound to the account whose
/// repository it was read for.
final localDataResetProvider = Provider.autoDispose<LocalDataReset>(
  (ref) => LocalDataReset(ref.watch(chatRepositoryProvider)),
);

class LocalDataReset {
  const LocalDataReset(this._repository);

  final ChatRepository _repository;

  /// Whether the current open failure permits a reset.
  Future<bool> available() => _repository.canResetLocalData();

  /// Deletes this account's local data after the user confirmed.
  Future<void> run() => _repository.resetLocalData();
}

/// The connection phases the banner shows; `updateRequired` drives the router
/// instead and never reaches the banner (`design/14` §0). `serverUpdateNeeded`
/// is a resync only a server update can finish (ADR-029). `replaced` waits for
/// the user to reconnect, and is never a sign-out (ADR-040). `connectionFailed`
/// waits for the user to retry, with no sign-out or modal (ADR-042, UID-023).
enum ChatConnection {
  live,
  connecting,
  updating,
  offline,
  serverUpdateNeeded,
  replaced,
  connectionFailed,
}

/// Connection state for the banner (UID-018): the phase, and how long it has
/// not been live, which only ever reads zero or [bannerThreshold].
class ConnectionStatus {
  const ConnectionStatus({
    this.phase = ChatConnection.live,
    this.notLiveFor = Duration.zero,
  });

  /// The banner waits this long before it shows (UID-018).
  static const Duration bannerThreshold = Duration(seconds: 2);

  final ChatConnection phase;
  final Duration notLiveFor;

  @override
  bool operator ==(Object other) =>
      other is ConnectionStatus &&
      other.phase == phase &&
      other.notLiveFor == notLiveFor;

  @override
  int get hashCode => Object.hash(phase, notLiveFor);
}

/// The engine's phase for the banner, which waits two seconds before it
/// reports "not live", so fast reconnects never flash it (UID-018).
final connectionStatusProvider =
    NotifierProvider.autoDispose<ConnectionStatusController, ConnectionStatus>(
      ConnectionStatusController.new,
    );

class ConnectionStatusController extends Notifier<ConnectionStatus> {
  Timer? _threshold;

  @override
  ConnectionStatus build() {
    final repository = ref.watch(chatRepositoryProvider);
    ref.onDispose(() {
      _threshold?.cancel();
      // The next account waits anew: this notifier stays.
      _threshold = null;
    });
    try {
      final subscription = repository.watchConnection().listen(
        _onPhase,
        onError: (Object _) {},
      );
      ref.onDispose(subscription.cancel);
    } on UnimplementedError {
      // The engine is not wired yet, so there is nothing to report.
    }
    return const ConnectionStatus();
  }

  void _onPhase(ConnectionPhase phase) {
    final connection = switch (phase) {
      ConnectionPhase.live => ChatConnection.live,
      ConnectionPhase.connecting => ChatConnection.connecting,
      ConnectionPhase.updating => ChatConnection.updating,
      ConnectionPhase.offline => ChatConnection.offline,
      ConnectionPhase.serverUpdateNeeded => ChatConnection.serverUpdateNeeded,
      ConnectionPhase.replaced => ChatConnection.replaced,
      ConnectionPhase.connectionFailed => ChatConnection.connectionFailed,
      // The router blocks on the update screen; the banner ignores it.
      ConnectionPhase.updateRequired => null,
    };
    if (connection == null) return;
    if (connection == ChatConnection.live) {
      _threshold?.cancel();
      _threshold = null;
      state = const ConnectionStatus();
      return;
    }
    state = ConnectionStatus(phase: connection, notLiveFor: state.notLiveFor);
    _threshold ??= Timer(ConnectionStatus.bannerThreshold, () {
      state = ConnectionStatus(
        phase: state.phase,
        notLiveFor: ConnectionStatus.bannerThreshold,
      );
    });
  }

  /// The banner's reconnect action after `replaced`, and its retry after
  /// `connectionFailed`: the engine restarts with the same session, and the next
  /// phase arrives through [watchConnection] (ADR-040, ADR-042). A failure
  /// keeps the banner up, so the user can tap again.
  Future<void> reconnect() async {
    try {
      await ref.read(chatRepositoryProvider).reconnect();
    } on Object {
      // Still replaced or offline; the banner keeps offering the action.
    }
  }
}

/// Repository actions a conversation screen may trigger (UIA-003).
final chatActionsProvider = Provider.autoDispose<ChatActions>((ref) {
  return ChatActions(ref.watch(chatRepositoryProvider));
});

class ChatActions {
  const ChatActions(this._repository);

  final ChatRepository _repository;

  /// Loads one older page when the timeline is scrolled near its top
  /// (UIA-029).
  Future<void> loadOlder(String conversationId, {int? beforeSequence}) =>
      _repository.loadOlder(conversationId, beforeSequence: beforeSequence);
}
