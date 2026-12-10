import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../../../core/validation/relay_validators.dart';
import '../data/chat_models.dart';
import '../data/chat_repository.dart';

/// What New chat shows for the text in its field (`design/14` §2).
sealed class NewChatState {
  const NewChatState();
}

/// The field is empty: the helper shows.
final class NewChatIdle extends NewChatState {
  const NewChatIdle();
}

/// Typing text that isn't a handle yet; nothing shows until the debounce.
final class NewChatTyping extends NewChatState {
  const NewChatTyping(this.handle);

  final String handle;
}

/// The text fails the handle rule after 400 ms without typing.
final class NewChatInvalid extends NewChatState {
  const NewChatInvalid(this.handle);

  final String handle;
}

/// A valid handle waits for the debounce or its lookup.
final class NewChatSearching extends NewChatState {
  const NewChatSearching(this.handle);

  final String handle;
}

/// Someone else holds [handle]; [opening] while the chat is being opened.
final class NewChatFound extends NewChatState {
  const NewChatFound(this.handle, {this.opening = false});

  final String handle;
  final bool opening;
}

/// The handle is the signed-in account's own.
final class NewChatSelf extends NewChatState {
  const NewChatSelf(this.handle);

  final String handle;
}

/// No account holds [handle].
final class NewChatNotFound extends NewChatState {
  const NewChatNotFound(this.handle);

  final String handle;
}

/// The lookup or the open failed for another reason; Retry looks it up again.
final class NewChatError extends NewChatState {
  const NewChatError(this.handle, this.failure);

  final String handle;
  final RelayFailure failure;
}

final newChatProvider =
    NotifierProvider.autoDispose<NewChatController, NewChatState>(
      NewChatController.new,
    );

/// Debounced handle lookup and opening the chat (`design/14` §2). Every
/// keystroke starts a new query, and results of older queries are dropped.
class NewChatController extends Notifier<NewChatState> {
  static const Duration debounce = Duration(milliseconds: 400);

  Timer? _debounce;
  int _query = 0;
  Future<void>? _pendingLookup;
  int? _pendingLookupQuery;
  bool _submitting = false;

  @override
  NewChatState build() {
    ref.onDispose(() => _debounce?.cancel());
    return const NewChatIdle();
  }

  bool get _isOpening => switch (state) {
    NewChatFound(:final opening) => opening,
    _ => false,
  };

  /// The field's text changed. Ignored while opening a chat so an in-flight
  /// `openDirect` result cannot be discarded.
  void query(String text) {
    if (_isOpening) return;
    final handle = text.trim();
    _debounce?.cancel();
    _pendingLookup = null;
    _pendingLookupQuery = null;
    _submitting = false;
    final query = ++_query;
    if (handle.isEmpty) {
      state = const NewChatIdle();
      return;
    }
    final valid = RelayValidators.handle(handle) == null;
    state = valid ? NewChatSearching(handle) : NewChatTyping(handle);
    _debounce = Timer(debounce, () {
      if (valid) {
        _startLookup(handle, query);
      } else {
        state = NewChatInvalid(handle);
      }
    });
  }

  /// Looks the handle of a failed lookup or open up again.
  void retry() {
    if (_isOpening) return;
    final current = state;
    if (current is! NewChatError) return;
    _debounce?.cancel();
    _submitting = false;
    final query = ++_query;
    state = NewChatSearching(current.handle);
    _startLookup(current.handle, query);
  }

  void _startLookup(String handle, int query) {
    _pendingLookupQuery = query;
    _pendingLookup = _lookup(handle, query).whenComplete(() {
      if (_pendingLookupQuery == query) {
        _pendingLookup = null;
        _pendingLookupQuery = null;
      }
    });
  }

  /// Opens the chat with the found handle, running or awaiting any pending
  /// lookup when submitted early; its id, or null when it failed and the state
  /// says why.
  Future<String?> open() async {
    final current = state;
    if (current is NewChatTyping) {
      _debounce?.cancel();
      state = NewChatInvalid(current.handle);
      return null;
    }
    if (current is NewChatSearching) {
      if (_submitting) return null;
      final query = _query;
      _submitting = true;
      try {
        if (_debounce?.isActive ?? false) {
          _debounce!.cancel();
          _startLookup(current.handle, query);
        }
        final pending = _pendingLookup;
        if (pending != null && _pendingLookupQuery == query) {
          await pending;
        }
      } finally {
        if (_current(query)) _submitting = false;
      }
      if (!_current(query)) return null;
      final resolved = state;
      if (resolved is! NewChatFound) return null;
      return _openFound(resolved.handle);
    }
    if (current is! NewChatFound || current.opening) return null;
    _debounce?.cancel();
    return _openFound(current.handle);
  }

  Future<String?> _openFound(String handle) async {
    final query = ++_query;
    state = NewChatFound(handle, opening: true);
    try {
      final conversation = await ref
          .read(chatRepositoryProvider)
          .openDirect(handle);
      if (!_current(query)) return null;
      state = NewChatFound(handle);
      return conversation.id;
    } on RelayFailure catch (failure) {
      if (_current(query)) state = _openFailed(handle, failure);
      return null;
    } on Object {
      if (_current(query)) {
        state = NewChatError(
          handle,
          const RelayFailure(RelayErrorCode.internal),
        );
      }
      return null;
    }
  }

  Future<void> _lookup(String handle, int query) async {
    try {
      final result = await ref.read(chatRepositoryProvider).lookup(handle);
      if (!_current(query)) return;
      state = switch (result) {
        UserFound() => NewChatFound(handle),
        UserIsSelf() => NewChatSelf(handle),
        UserNotFound() => NewChatNotFound(handle),
      };
    } on RelayFailure catch (failure) {
      if (_current(query)) state = NewChatError(handle, failure);
    } on Object {
      if (_current(query)) {
        state = NewChatError(
          handle,
          const RelayFailure(RelayErrorCode.internal),
        );
      }
    }
  }

  bool _current(int query) => ref.mounted && query == _query;

  /// `invalid_request` from opening is the server refusing a chat with
  /// yourself (`design/14` §2).
  static NewChatState _openFailed(String handle, RelayFailure failure) {
    return switch (failure.code) {
      RelayErrorCode.invalidRequest => NewChatSelf(handle),
      RelayErrorCode.notFound => NewChatNotFound(handle),
      _ => NewChatError(handle, failure),
    };
  }
}
