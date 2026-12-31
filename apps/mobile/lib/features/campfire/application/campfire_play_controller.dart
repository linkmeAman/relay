import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/campfire_repository.dart';
import '../domain/campfire_game.dart';
import 'campfire_play_state.dart';
import 'campfire_providers.dart';

/// One open puzzle, by its ID. An open daily puzzle stays the same one after
/// midnight.
final campfirePlayProvider = NotifierProvider.autoDispose
    .family<CampfirePlayController, CampfireState, String>(
      CampfirePlayController.new,
    );

class CampfirePlayController extends Notifier<CampfireState> {
  CampfirePlayController(this._puzzleId);

  final String _puzzleId;

  /// Counts restarts: a late answer from before one changes nothing.
  int _generation = 0;

  /// The boards that Undo goes back to. Only while the page is open.
  final List<List<FireCell>> _undo = [];

  // What the worker still has to do. The board goes first, because the engine
  // gives a hint for the board it holds.
  bool _boardWaits = false;
  bool _hintWaits = false;
  bool _working = false;

  /// Whether the page is in sight, with the app in front.
  bool _inSight = false;

  /// When the timer started, and null while it stands.
  Duration? _startedAt;
  Duration _activeBefore = Duration.zero;
  Timer? _tick;

  @override
  CampfireState build() {
    ref.watch(campfireRepositoryProvider);
    ref.onDispose(() {
      _generation += 1;
      _tick?.cancel();
    });
    _undo.clear();
    _boardWaits = _hintWaits = _working = false;
    _startedAt = null;
    unawaited(_load());
    return const CampfireLoading();
  }

  Future<void> _load() async {
    final generation = ++_generation;
    try {
      // Future.sync, also below: an error never arrives while Flutter or
      // [build] still runs.
      final game = await Future.sync(
        () => ref.read(campfireRepositoryProvider).open(_puzzleId),
      );
      if (generation != _generation) return;
      _activeBefore = game.active;
      state = CampfirePlay(game);
      if (_inSight) _startTimer();
    } on Object catch (error) {
      if (generation != _generation) return;
      state = CampfireFailed(_failure(error));
    }
  }

  static RelayFailure _failure(Object error) => error is RelayFailure
      ? error
      : const RelayFailure(RelayErrorCode.unknown);

  void reload() {
    if (state is! CampfireFailed) return;
    state = const CampfireLoading();
    unawaited(_load());
  }

  // The timer.

  /// Tells whether the person sees the page. Safe while Flutter builds: it
  /// changes no state before the next event.
  void setInSight(bool inSight) {
    if (inSight == _inSight) return;
    _inSight = inSight;
    if (inSight) {
      _startTimer();
    } else {
      _stopTimer();
    }
  }

  Duration get _active => switch (_startedAt) {
    null => _activeBefore,
    final start => _activeBefore + ref.read(campfireElapsedProvider)() - start,
  };

  void _startTimer() {
    if (_startedAt != null) return;
    if (state case CampfirePlay(:final game) when !game.isSolved) {
      _startedAt = ref.read(campfireElapsedProvider)();
      _scheduleTick();
    }
  }

  /// Ticks when the next whole second is reached.
  void _scheduleTick() {
    const second = Duration.microsecondsPerSecond;
    _tick = Timer(
      Duration(microseconds: second - _active.inMicroseconds % second),
      () {
        if (state case final CampfirePlay play) {
          state = play.next(
            game: play.game.copyWith(active: _active),
            hint: play.hint,
            trouble: play.trouble,
          );
          _scheduleTick();
        }
      },
    );
  }

  /// Keeps the time as well: the page may never come back.
  void _stopTimer() {
    if (_startedAt == null) return;
    _holdTime();
    _boardWaits = true;
    unawaited(_work());
  }

  void _holdTime() {
    _tick?.cancel();
    _activeBefore = _active;
    _startedAt = null;
  }

  // The board.

  /// Empty, cross, fire and empty again.
  void tap(int cell) => _put(
    cell,
    (before) => switch (before) {
      FireCell.empty => FireCell.mark,
      FireCell.mark => FireCell.fire,
      FireCell.fire => FireCell.empty,
    },
  );

  void setFire(int cell) => _put(cell, (_) => FireCell.fire);

  void _put(int cell, FireCell Function(FireCell before) change) {
    if (_open case final play?) {
      final before = play.game.cells;
      final after = change(before[cell]);
      if (after == before[cell]) return;
      _undo.add(before);
      _show(play, [...before]..[cell] = after);
    }
  }

  void clear() {
    if (_open case final play? when play.game.filled > 0) {
      _undo.add(play.game.cells);
      _show(play, List.filled(play.game.cells.length, FireCell.empty));
    }
  }

  void undo() {
    if (_open case final play? when _undo.isNotEmpty) {
      _show(play, _undo.removeLast());
    }
  }

  void hint() {
    if (_open case final play?) {
      _hintWaits = true;
      // Asking again answers an old "no hint". A board that is not saved yet
      // stays told until its save works.
      state = play.next(
        hinting: true,
        hint: null,
        trouble: play.trouble == CampfireTrouble.hint ? null : play.trouble,
      );
      unawaited(_work());
    }
  }

  /// Tries again what did not work.
  void retry() {
    if (_open case final play?) {
      if (play.trouble == CampfireTrouble.hint) return hint();
      _boardWaits = true;
      unawaited(_work());
    }
  }

  /// The game while its board takes changes.
  CampfirePlay? get _open => switch (state) {
    final CampfirePlay play when !play.game.isSolved && !play.hinting => play,
    _ => null,
  };

  void _show(CampfirePlay play, List<FireCell> cells) {
    state = play.next(
      game: play.game.copyWith(cells: cells),
      canUndo: _undo.isNotEmpty,
      hint: null,
      trouble: play.trouble,
    );
    _boardWaits = true;
    unawaited(_work());
  }

  // The engine.

  /// Does what waits, one call at a time. Changes made during a save go
  /// together with the next one, so the newest board is always kept.
  Future<void> _work() async {
    if (_working) return;
    _working = true;
    final generation = _generation;
    // Leaving right after a tap loses nothing (UIA-024).
    final kept = ref.keepAlive();
    try {
      while (_boardWaits || _hintWaits) {
        final done = _boardWaits
            ? await _save(generation)
            : await _askHint(generation);
        if (!done) return;
      }
    } finally {
      if (generation == _generation) {
        _working = false;
        kept.close();
      }
    }
  }

  /// False when the work has to stop.
  Future<bool> _save(int generation) async {
    _boardWaits = false;
    final sent = (state as CampfirePlay).game.cells;
    final CampfireGame saved;
    try {
      saved = await Future.sync(
        () =>
            ref.read(campfireRepositoryProvider).save(_puzzleId, sent, _active),
      );
    } on Object {
      if (generation != _generation) return false;
      _boardWaits = true;
      _fail(CampfireTrouble.save);
      return false;
    }
    if (generation != _generation) return false;
    ref.invalidate(campfireTodayProvider);
    if (saved.isSolved) return _finish(saved);
    final play = state as CampfirePlay;
    state = play.next(
      game: play.game.copyWith(
        conflicts: saved.conflicts,
        nightBroken: saved.nightBroken,
      ),
      hint: play.hint,
      trouble: null,
    );
    return true;
  }

  Future<bool> _askHint(int generation) async {
    _hintWaits = false;
    final before = (state as CampfirePlay).game.cells;
    final CampfireGame after;
    try {
      after = await Future.sync(
        () => ref.read(campfireRepositoryProvider).hint(_puzzleId, _active),
      );
    } on Object {
      if (generation != _generation) return false;
      _fail(CampfireTrouble.hint);
      return false;
    }
    if (generation != _generation) return false;
    ref.invalidate(campfireTodayProvider);
    if (after.isSolved) return _finish(after);
    final play = state as CampfirePlay;
    final hint = CampfireHint.between(before, after.cells);
    if (hint != null) _undo.add(before);
    state = play.next(
      game: play.game.copyWith(
        cells: after.cells,
        hints: after.hints,
        conflicts: after.conflicts,
        nightBroken: after.nightBroken,
      ),
      canUndo: _undo.isNotEmpty,
      hinting: false,
      hint: hint,
      trouble: null,
    );
    return true;
  }

  void _fail(CampfireTrouble trouble) {
    _hintWaits = false;
    state = (state as CampfirePlay).next(
      hinting: false,
      hint: null,
      trouble: trouble,
    );
  }

  /// The last correct fire solves the game even if a square changes before its
  /// save returns; the board stays open for taps during saves.
  bool _finish(CampfireGame solved) {
    _holdTime();
    _boardWaits = _hintWaits = false;
    _undo.clear();
    ref.invalidate(campfireWeekProvider);
    state = CampfirePlay(solved);
    return false;
  }
}
