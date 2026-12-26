import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/contacts_repository.dart';
import 'conversation_controller.dart';

/// Whether a block or unblock of the person in one chat is under way, shared by
/// all its controls (ADR-063). Until the chat's stored summary shows the new
/// state nothing else changes on screen, and the wait for it has an end.
final contactActionProvider = NotifierProvider.autoDispose
    .family<ContactActionController, bool, String>(ContactActionController.new);

/// Why a block or unblock did not come about.
sealed class ContactChangeFailure {
  const ContactChangeFailure();
}

/// It certainly did not happen.
final class ContactChangeRefused extends ContactChangeFailure {
  const ContactChangeRefused(this.failure);

  final RelayFailure failure;
}

/// Nobody knows: the answer was lost, and the summary didn't show the change
/// in time either.
final class ContactChangeUnconfirmed extends ContactChangeFailure {
  const ContactChangeUnconfirmed();
}

class ContactActionController extends Notifier<bool> {
  ContactActionController(this._conversationId);

  /// How long the summary may take after the answer. Another device can have
  /// reversed the change, and then it never shows it.
  static const Duration summaryWait = Duration(seconds: 10);

  final String _conversationId;

  /// The running wait for the summary.
  Completer<bool>? _wait;
  ProviderSubscription<ChatContact?>? _summary;
  Timer? _limit;

  /// Counts the restarts, so a late answer of an old account changes nothing.
  int _generation = 0;

  @override
  bool build() {
    ref.watch(contactsRepositoryProvider);
    ref.onDispose(() {
      _generation += 1;
      _endWait(false);
    });
    return false;
  }

  /// Whether the summary shows [blocked] now or within [summaryWait].
  Future<bool> _showsInTime(bool blocked) {
    _endWait(false);
    final wait = _wait = Completer<bool>();
    _limit = Timer(summaryWait, () => _endWait(false));
    // Not `ref.listen`: it rests while no screen shows this chat. Someone who
    // left the chat would then hear "Couldn't confirm" about a stored block.
    _summary = ref.container.listen(chatContactProvider(_conversationId), (
      _,
      contact,
    ) {
      if (contact?.blockedByMe == blocked) _endWait(true);
    });
    if (_summary?.read()?.blockedByMe == blocked) _endWait(true);
    return wait.future;
  }

  void _endWait(bool shown) {
    _limit?.cancel();
    _limit = null;
    _summary?.close();
    _summary = null;
    _wait?.complete(shown);
    _wait = null;
  }

  /// Asks the server for the change and waits until the summary shows it.
  /// Returns why it failed, or null: also when another request runs, when the
  /// summary shows the change although the answer was lost, and when the server
  /// confirmed it but the summary never showed it. What is stored counts then.
  Future<ContactChangeFailure?> setBlocked({
    required String userId,
    required bool blocked,
  }) async {
    if (state) return null;
    state = true;
    final generation = _generation;
    // Someone who leaves the chat and comes back still finds the request, and
    // can't start it twice (UIA-024).
    final kept = ref.keepAlive();
    ContactChangeFailure? failure;
    try {
      await ref
          .read(contactsRepositoryProvider)
          .setBlocked(
            userId: userId,
            conversationId: _conversationId,
            blocked: blocked,
          );
    } on RelayFailure catch (error) {
      failure = _isRefusal(error.code)
          ? ContactChangeRefused(error)
          : const ContactChangeUnconfirmed();
    } on Object {
      failure = const ContactChangeUnconfirmed();
    }
    if (!ref.mounted || generation != _generation) return null;
    final shown = failure is ContactChangeRefused
        ? ref.read(chatContactProvider(_conversationId))?.blockedByMe == blocked
        : await _showsInTime(blocked);
    if (!ref.mounted || generation != _generation) return null;
    state = false;
    kept.close();
    return shown ? null : failure;
  }

  /// Whether [code] says that the server, or the engine before it, turned the
  /// request down. After the others it may have happened all the same.
  static bool _isRefusal(RelayErrorCode code) => switch (code) {
    RelayErrorCode.network ||
    RelayErrorCode.internal ||
    RelayErrorCode.storage ||
    RelayErrorCode.unknown => false,
    _ => true,
  };
}
