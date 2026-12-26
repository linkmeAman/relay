import 'dart:async';
import 'dart:convert';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show KeepAliveLink;

import '../../../core/errors/relay_failure.dart';
import '../data/chat_repository.dart';
import '../data/draft_models.dart';

/// What a send, retry or delete did (`design/14` §3.3): the screen clears
/// the field only after [SendSucceeded].
sealed class SendResult {
  const SendResult();
}

final class SendSucceeded extends SendResult {
  const SendSucceeded();
}

final class SendFailed extends SendResult {
  const SendFailed(this.failure);

  final RelayFailure failure;
}

/// Nobody can tell yet whether it was sent. The message box holds the text
/// until [ComposerController.tryAgain] brings an answer (ADR-061).
final class SendUnanswered extends SendResult {
  const SendUnanswered();
}

/// Nothing was sent: blank, too long, another send is in flight, or the box
/// takes no text.
final class SendSkipped extends SendResult {
  const SendSkipped();
}

/// When typed text is saved (ADR-061). These are start values to be measured,
/// not promises. Leaving the chat, going to the background and emptying the box
/// save at once.
abstract final class DraftSaveTimes {
  /// After the last key.
  static const Duration pause = Duration(seconds: 1);

  /// At the latest, while typing goes on.
  static const Duration steady = Duration(seconds: 3);
}

/// What the line under the message box says (`design/14` §3.3).
enum ComposerNotice {
  /// The stored text could not be read; the box stays closed.
  unreadable,

  /// Nobody knows whether the text was sent; the box holds it.
  sendUnanswered,

  /// The last save failed, so the text is only in memory.
  notSaved,

  /// The text is too long to be kept.
  tooLong,
}

/// What one conversation's composer holds (UID-035): the unsent text, while a
/// send runs the text that was submitted, and a failure not shown yet. It holds
/// message text, so it has no `toString` that would show it (SEC-001).
class ComposerState {
  const ComposerState({
    this.text = '',
    this.submitted,
    this.failure,
    this.takesText = false,
    this.notice,
    this.tryingAgain = false,
  });

  /// The text in the field.
  final String text;

  /// The text being sent, or null when no send runs.
  final String? submitted;

  /// Why the last send failed, until a screen has shown it or the user went on.
  final RelayFailure? failure;

  /// Whether the user can type: not before the stored text was read, and not
  /// while a send has no answer.
  final bool takesText;

  final ComposerNotice? notice;

  /// Whether the "Try again" of [notice] is running.
  final bool tryingAgain;

  bool get sending => submitted != null;

  @override
  bool operator ==(Object other) =>
      other is ComposerState &&
      other.text == text &&
      other.submitted == submitted &&
      other.failure == failure &&
      other.takesText == takesText &&
      other.notice == notice &&
      other.tryingAgain == tryingAgain;

  @override
  int get hashCode =>
      Object.hash(text, submitted, failure, takesText, notice, tryingAgain);
}

/// The message boxes in memory, also those whose chat was left, so the app can
/// have them all saved before it goes to the background.
final openComposersProvider = Provider<OpenComposers>((ref) => OpenComposers());

class OpenComposers {
  final Set<_DraftOwner> _owners = {};

  /// Saves every text that is not stored yet, at once.
  void saveNow() {
    for (final owner in _owners.toList()) {
      owner.saveNow();
    }
  }
}

/// The only owner of a chat's unsent text in the app: it reads, saves and sends
/// it (ADR-061). The text outlives its screen but not its account: the app
/// invalidates this family when the account changes or ends, and a reset of the
/// local data does the same (`design/14` §3.3).
final composerProvider = NotifierProvider.autoDispose
    .family<ComposerController, ComposerState, String>(ComposerController.new);

/// Whether a chat's message box can go away without risk: nothing in it is
/// unsaved, and no save of new text and no send waits for its answer. A box
/// that was not opened yet holds nothing. A block replaces the box only then
/// (ADR-063). Not part of [ComposerState], because a save changes nothing in
/// the box.
final composerSettledProvider = NotifierProvider.autoDispose
    .family<ComposerSettled, bool, String>((_) => ComposerSettled());

class ComposerSettled extends Notifier<bool> {
  @override
  bool build() => true;

  void _set(bool settled) => state = settled;
}

class ComposerController extends Notifier<ComposerState> {
  ComposerController(this._conversationId);

  /// The engine's body limit in UTF-8 bytes (`design/14` §3.3).
  static const int maxBytes = 8192;

  /// Above this the composer shows how many bytes are left.
  static const int warnBytes = 7000;

  /// UTF-8 length of [text], as the limit counts it.
  static int byteLength(String text) => utf8.encode(text).length;

  final String _conversationId;

  /// Of the present account. An invalidation ends it and [build] makes a new
  /// one, so nothing of the old account can reach the new one.
  late _DraftOwner _owner;

  @override
  ComposerState build() {
    // Keeps it as long as this box, which alone writes it.
    ref.listen(composerSettledProvider(_conversationId), (_, _) {});
    final composers = ref.read(openComposersProvider);
    final owner = _owner = _DraftOwner(
      ref,
      ref.read(chatRepositoryProvider),
      _conversationId,
      (next, {required settled}) {
        state = next;
        ref
            .read(composerSettledProvider(_conversationId).notifier)
            ._set(settled);
      },
    );
    composers._owners.add(owner);
    ref.onDispose(() {
      composers._owners.remove(owner);
      owner.end();
    });
    owner.start();
    return const ComposerState();
  }

  /// Takes over what the field now holds.
  void edit(String text) => _owner.edit(text);

  /// Saves what is not stored yet, at once: something lies over the chat.
  void saveNow() => _owner.saveNow();

  /// The chat is left: the last save, which the chat list hears of. It changes
  /// no state before the engine has answered, so a widget may call it while it
  /// is taken down.
  void leave() => _owner.leave();

  /// Sends [text], resolving only once the engine has stored it or refused it.
  /// Success removes the submitted text here, so it is gone even when the
  /// screen was closed meanwhile. A failure keeps the text and waits in
  /// [ComposerState.failure] for the chat's screen, which may be another one
  /// than the one that sent.
  Future<SendResult> send(String text) async {
    final body = text.trim();
    if (body.isEmpty || byteLength(body) > maxBytes) return const SendSkipped();
    return _owner.send(text);
  }

  /// The button next to [ComposerState.notice]: reads the stored text again, or
  /// repeats the send that has no answer.
  Future<SendResult> tryAgain() => _owner.tryAgain();

  /// Hands out the failure of the last send once, so it is never shown twice.
  RelayFailure? takeFailure() => _owner.takeFailure();

  /// Queues a failed send again (UID-020).
  Future<SendResult> retry(String clientMessageId) {
    return _run(
      () => ref
          .read(chatRepositoryProvider)
          .retry(_conversationId, clientMessageId),
    );
  }

  /// Deletes a failed send from this device (UID-020).
  Future<SendResult> discard(String clientMessageId) {
    return _run(
      () => ref
          .read(chatRepositoryProvider)
          .discard(_conversationId, clientMessageId),
    );
  }

  static Future<SendResult> _run(Future<void> Function() action) async {
    try {
      await action();
      return const SendSucceeded();
    } on RelayFailure catch (failure) {
      return SendFailed(failure);
    } on Object {
      return const SendFailed(RelayFailure(RelayErrorCode.internal));
    }
  }
}

/// One text on its way out, from the tap on Send to a certain answer.
class _Attempt {
  _Attempt(this.text);

  final String text;

  /// Chosen before the first call and kept for every repeat (ADR-006); null
  /// until then.
  String? id;

  /// Whether a call is to be made, or runs.
  bool wanted = true;

  /// A call was made that nobody knows the end of. Until a certain answer
  /// nothing may be saved: the repeat could remove it.
  bool unanswered = false;

  /// Whether the engine itself knows that this send is open and refuses saves.
  /// Only then is the save on leaving allowed, which writes nothing and tells
  /// the chat list. Never true for an owner that was opened later.
  bool engineKnows = false;

  /// Whether the box still starts with [text] itself. Once the user has changed
  /// that part, nothing is removed after the send: the same words typed again
  /// are new text.
  bool intact = true;

  Completer<SendResult> answer = Completer();

  void finish(SendResult result) {
    if (!answer.isCompleted) answer.complete(result);
  }
}

/// Carries out open, save and send for one chat and one account, one command at
/// a time: the next one starts when the answer to the last is there (ADR-061).
/// Typing meanwhile only changes what the next save takes.
class _DraftOwner {
  _DraftOwner(
    this._ref,
    this._repository,
    this._conversationId,
    this._setState,
  );

  /// Unmounted once the account has ended or nobody needs this box any more.
  final Ref _ref;
  final ChatRepository _repository;
  final String _conversationId;
  final void Function(ComposerState, {required bool settled}) _setState;

  KeepAliveLink? _kept;

  /// The text in the box, and why the last send failed.
  String _text = '';
  RelayFailure? _failure;

  /// Whether the stored text was read. Before that the box is closed.
  bool _opened = false;
  bool _openWanted = true;
  bool _unreadable = false;

  /// Null while the engine knows no owner, so the next command opens again.
  BigInt? _ticket;

  /// The id for the next text, as the last answer named it.
  String _nextId = '';

  /// What is stored, empty for nothing; null when nobody knows.
  String? _stored = '';

  /// What a running save writes, null when none runs. If it works, this is what
  /// is stored, so whether something changed is judged by it.
  String? _writing;

  /// The text in the box, if the engine found it too long to be kept.
  String? _refused;
  ComposerNotice? _saveNotice;

  _Attempt? _attempt;

  bool _working = false;

  /// Whether a save was asked for. A command clears it before its call, so what
  /// is asked for meanwhile stands, however the call ends.
  bool _saveWanted = false;

  /// Whether the chat was left since the last change, and whether something was
  /// saved that the chat list has not heard of.
  bool _left = false;
  bool _unannounced = false;

  /// Whether the last command opened again after `notOpen`. A second `notOpen`
  /// right after it counts as a failure, so this can't go on forever.
  bool _reopened = false;

  /// Replaced by another owner or signed out: no command follows any more.
  bool _stopped = false;

  Timer? _pause;
  Timer? _steady;

  /// Blank text is not worth keeping.
  String get _toKeep => _text.trim().isEmpty ? '' : _text;

  bool get _changed => _toKeep != (_writing ?? _stored) && _toKeep != _refused;

  /// Judged by what is certainly stored, so a save under way doesn't count.
  bool get _settled =>
      !_opened || (_attempt == null && _writing == null && _toKeep == _stored);

  bool get _saveNeeded => _changed || (_left && _unannounced);

  void start() {
    _keep();
    // Not at once: the provider is still being built and has no state yet.
    scheduleMicrotask(_work);
  }

  void end() {
    _stopTimers();
    _attempt?.finish(const SendSkipped());
  }

  void edit(String text) {
    if (!_ref.mounted || !_opened || text == _text) return;
    final attempt = _attempt;
    if (attempt != null && !text.startsWith(attempt.text)) {
      attempt.intact = false;
    }
    _text = text;
    _failure = null;
    _left = false;
    if (_toKeep != _refused) _refused = null;
    if (_toKeep == _stored ||
        (_toKeep.isEmpty && _saveNotice == ComposerNotice.tooLong)) {
      _saveNotice = null;
    }
    _publish();
    if (_stopped) return;
    if (!_changed) return _stopTimers();
    if (_toKeep.isEmpty) return saveNow();
    _pause?.cancel();
    _pause = Timer(DraftSaveTimes.pause, saveNow);
    _steady ??= Timer(DraftSaveTimes.steady, saveNow);
  }

  void saveNow() {
    if (!_ref.mounted) return;
    _stopTimers();
    // A running save may fail, so then the wish stands for its text too.
    _saveWanted = _saveWanted || _saveNeeded || _writing != null;
    unawaited(_work());
  }

  void leave() {
    _left = true;
    saveNow();
  }

  Future<SendResult> send(String text) {
    if (!_ref.mounted || !_opened || _stopped || _attempt != null) {
      return Future.value(const SendSkipped());
    }
    final attempt = _attempt = _Attempt(text);
    _text = text;
    _failure = null;
    _publish();
    unawaited(_work());
    return attempt.answer.future;
  }

  Future<SendResult> tryAgain() {
    if (!_ref.mounted || _stopped) return Future.value(const SendSkipped());
    final attempt = _attempt;
    if (attempt != null && attempt.unanswered && !attempt.wanted) {
      attempt
        ..wanted = true
        ..answer = Completer();
      _publish();
      unawaited(_work());
      return attempt.answer.future;
    }
    if (!_opened && !_openWanted) {
      _openWanted = true;
      _publish();
      unawaited(_work());
    }
    return Future.value(const SendSkipped());
  }

  RelayFailure? takeFailure() {
    final failure = _failure;
    if (failure == null || !_ref.mounted) return null;
    _failure = null;
    _publish();
    return failure;
  }

  void _stopTimers() {
    _pause?.cancel();
    _steady?.cancel();
    _pause = _steady = null;
  }

  Future<void> _work() async {
    if (_working || !_ref.mounted) return;
    _working = true;
    // The news for the list alone has nothing else that keeps the box.
    _keep();
    while (true) {
      final command = _next();
      if (command == null) break;
      await command();
      if (!_ref.mounted) return;
    }
    _working = _reopened = false;
    _keep();
  }

  /// A send comes before a save, so sent text is never stored again.
  Future<void> Function()? _next() {
    if (_stopped) return null;
    if (_openWanted) return _open;
    final attempt = _attempt;
    if (attempt != null && attempt.wanted) {
      return _ticket == null ? _open : _send;
    }
    if (!_saveWanted) return null;
    if (attempt != null) {
      return attempt.engineKnows && _left && _unannounced ? _save : null;
    }
    if (!_saveNeeded) {
      _saveWanted = false;
      return null;
    }
    return _ticket == null ? _open : _save;
  }

  Future<void> _open() async {
    final toSave = _saveWanted;
    _saveWanted = false;
    OpenedDraft? opened;
    try {
      opened = await _repository.openDraft(_conversationId);
    } on Object {
      // Said below.
    }
    if (!_ref.mounted) return;
    if (opened != null) {
      _ticket = opened.ticket;
      _nextId = opened.sendId;
      _stored = opened.text.trim().isEmpty ? '' : opened.text;
      _refused = null;
      if (_opened) {
        // The box keeps its own text, which is the newer one.
        _reopened = true;
        _saveWanted = _saveWanted || toSave;
        if (!_changed) _saveNotice = null;
        return _publish();
      }
      _openWanted = _unreadable = false;
      _opened = true;
      _text = opened.text;
    } else if (!_opened) {
      _openWanted = false;
      _unreadable = true;
    } else if (_attempt case final attempt? when attempt.wanted) {
      _notReached(attempt);
    } else {
      _saveFailed();
    }
    _publish();
  }

  Future<void> _save() async {
    final text = _toKeep;
    final leaving = _left;
    _stopTimers();
    _saveWanted = false;
    _unannounced = true;
    _writing = text;
    DraftSaveResult? result;
    try {
      result = await _repository.saveDraft(
        _conversationId,
        ticket: _ticket!,
        text: _text,
        leaving: leaving,
      );
    } on Object {
      // Nobody knows whether it is stored.
    }
    if (!_ref.mounted) return;
    _writing = null;
    final again = _reopened;
    _reopened = false;
    switch (result) {
      case DraftSaveResult.saved:
        _stored = text;
        _refused = null;
        _saveNotice = null;
      case DraftSaveResult.tooLong:
        // Another text by now gets its own save and answer.
        if (_toKeep == text) {
          _refused = text;
          _saveNotice = ComposerNotice.tooLong;
        }
      case DraftSaveResult.sendUnanswered:
        if (_attempt == null) _saveFailed();
      case DraftSaveResult.notOpen:
        _loseTicket();
        again ? _saveFailed() : _saveWanted = true;
      case DraftSaveResult.replaced:
        _stop(replaced: true);
      case DraftSaveResult.sessionEnded:
        _stop();
      case null:
        _saveFailed();
    }
    if (leaving &&
        (result == DraftSaveResult.saved ||
            result == DraftSaveResult.tooLong ||
            result == DraftSaveResult.sendUnanswered)) {
      _unannounced = false;
    }
    _publish();
  }

  Future<void> _send() async {
    final attempt = _attempt!;
    final id = attempt.id ??= _nextId;
    DraftSendResult result;
    try {
      result = await _repository.sendDraft(
        _conversationId,
        ticket: _ticket!,
        sendId: id,
        text: attempt.text,
      );
    } on Object {
      result = const DraftSendNoAnswer();
    }
    if (!_ref.mounted) return;
    final again = _reopened;
    _reopened = false;
    switch (result) {
      case DraftSent(:final nextSendId, :final draftKept):
        _nextId = nextSendId;
        _stored = draftKept ? null : '';
        // The chat list hears of the message, and with it of the removed draft.
        if (!draftKept) _unannounced = false;
        if (attempt.intact) _text = _text.substring(attempt.text.length);
        _settle(attempt, const SendSucceeded());
      case DraftNotSent(:final sendId):
        _nextId = sendId;
        // Saved in any case: the id can be another one now.
        _stored = null;
        _settle(attempt, _notStored);
      case DraftNotAccepted():
        _settle(
          attempt,
          const SendFailed(RelayFailure(RelayErrorCode.invalidInput)),
        );
      case DraftSendNotReached():
        _notReached(attempt);
      case DraftSendNotOpen():
        _loseTicket();
        // Nothing was done, so a first attempt takes the id of the next open.
        if (!attempt.unanswered) attempt.id = null;
        if (again) _notReached(attempt);
      case DraftSendUnknown():
        _hold(attempt, engineKnows: true);
      case DraftSendNoAnswer():
        _hold(attempt, engineKnows: false);
      case DraftSendReplaced():
        _stop(replaced: true);
      case DraftSendSessionEnded():
        _stop();
    }
    _publish();
  }

  /// The engine works on its own database only, so this is what stood in the
  /// way.
  static const SendResult _notStored = SendFailed(
    RelayFailure(RelayErrorCode.storage),
  );

  /// A certain answer: the box is free again, and what is in it is saved under
  /// the id for the next text.
  void _settle(_Attempt attempt, SendResult result) {
    _attempt = null;
    _refused = null;
    if (result is SendFailed) _failure = result.failure;
    if (!_changed) _saveNotice = null;
    _stopTimers();
    _saveWanted = _saveNeeded;
    attempt.finish(result);
  }

  void _hold(_Attempt attempt, {required bool engineKnows}) {
    attempt
      ..wanted = false
      ..unanswered = true
      ..engineKnows = engineKnows
      ..finish(const SendUnanswered());
  }

  /// This call did nothing. That says nothing about an earlier one.
  void _notReached(_Attempt attempt) => attempt.unanswered
      ? _hold(attempt, engineKnows: attempt.engineKnows)
      : _settle(attempt, _notStored);

  /// The engine knows no owner, so it knows nothing of an open send either.
  void _loseTicket() {
    _ticket = null;
    _attempt?.engineKnows = false;
  }

  void _saveFailed() {
    _stored = null;
    _refused = null;
    _saveNotice = ComposerNotice.notSaved;
  }

  void _stop({bool replaced = false}) {
    _stopped = true;
    _stopTimers();
    _saveNotice = replaced && _changed ? ComposerNotice.notSaved : null;
    _attempt?.finish(const SendSkipped());
    _attempt = null;
  }

  void _publish() {
    final attempt = _attempt;
    final held = attempt != null && attempt.unanswered;
    _setState(
      ComposerState(
        text: _text,
        submitted: attempt != null && attempt.wanted ? attempt.text : null,
        failure: _failure,
        takesText: _opened && !_stopped && !held,
        notice: _unreadable
            ? ComposerNotice.unreadable
            : held
            ? ComposerNotice.sendUnanswered
            : _saveNotice,
        tryingAgain: _openWanted || (held && attempt.wanted),
      ),
      settled: _settled,
    );
    _keep();
  }

  /// Keeps the provider alive only while there is unsent text, a command, a
  /// send without an answer or an emptied box that is not stored yet
  /// (UIA-024). The first read counts too: a second owner beside it could be
  /// replaced by the late one.
  void _keep() {
    if (!_stopped &&
        (_working ||
            _openWanted ||
            _attempt != null ||
            _toKeep.isNotEmpty ||
            _changed)) {
      _kept ??= _ref.keepAlive();
    } else {
      _kept?.close();
      _kept = null;
    }
  }
}
