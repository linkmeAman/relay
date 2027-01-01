import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show ProviderOrFamily;

import '../../../core/errors/relay_failure.dart';
import '../data/campfire_repository.dart';
import '../data/guest_campfire_repository.dart';
import '../domain/campfire_game.dart';
import 'campfire_play_state.dart';
import 'campfire_providers.dart';

/// One open puzzle, by its ID. An open daily puzzle stays the same one after
/// midnight.
final campfirePlayProvider = NotifierProvider.autoDispose
    .family<CampfirePlayController, CampfireState, String>(
      CampfirePlayController.new,
    );

/// The unfinished work of all puzzles, also of pages under the open one.
final _workProvider = Provider<Set<Future<void>>>((ref) => {});

/// Waits for the unfinished work of all puzzles, also for work that begins
/// meanwhile. A store that does not answer holds this up only for a while.
Future<void> finishCampfireWork(ProviderContainer container) async {
  final work = container.read(_workProvider);
  if (work.isEmpty) return;
  Future<void> finish() async {
    while (work.isNotEmpty) {
      await Future.wait(work);
    }
  }

  await finish().timeout(const Duration(seconds: 5), onTimeout: () {});
}

/// Reads everything again after the stored progress was replaced or cleared.
/// Open puzzles are dropped without one more save, or the old board would
/// come back. [invalidate] is the one of a container or a ref.
void refreshCampfire(void Function(ProviderOrFamily provider) invalidate) {
  invalidate(campfirePlayProvider);
  invalidate(campfireTodayProvider);
  invalidate(campfireWeekProvider);
}

/// One run of the worker, until nothing waits.
class _Run {
  /// Writes what still waited when the app changed to another store.
  Future<void> Function()? rest;
}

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
  _Run? _run;

  /// Whose puzzle it is.
  CampfireRepository? _repository;

  /// Whether the page is in sight, with the app in front.
  bool _inSight = false;

  /// When the timer started, and null while it stands.
  Duration? _startedAt;
  late Duration Function() _elapsed;
  Duration _activeBefore = Duration.zero;
  Timer? _tick;

  @override
  CampfireState build() {
    _changeTo(ref.watch(campfireRepositoryProvider));
    _elapsed = ref.read(campfireElapsedProvider);
    ref.onDispose(() {
      _generation += 1;
      _holdTime();
    });
    _undo.clear();
    _boardWaits = _hintWaits = false;
    _run = null;
    unawaited(_load());
    return const CampfireLoading();
  }

  /// A guest's moves that wait behind a save at a sign-in are still written, to
  /// the guest's own store. An account's are not: its store is closed by then.
  void _changeTo(CampfireRepository next) {
    final before = _repository;
    _repository = next;
    if (before == null ||
        identical(before, next) ||
        !identical(before, ref.read(guestCampfireProvider)?.games)) {
      return;
    }
    if ((_run, stateOrNull) case (final run?, CampfirePlay(:final game))
        when _boardWaits) {
      final active = _activeBefore;
      run.rest = () async {
        try {
          await before.save(_puzzleId, game.cells, active);
        } on Object {
          // Its page is gone: nobody is there to be told.
        }
      };
    }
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

  /// Finish the pending writes of every board before deleting the guest store.
  Future<void> prepareForClear() async {
    setInSight(false);
    await Future.wait(ref.read(_workProvider));
  }

  Duration get _active => switch (_startedAt) {
    null => _activeBefore,
    final start => _activeBefore + _elapsed() - start,
  };

  void _startTimer() {
    if (_startedAt != null) return;
    if (state case CampfirePlay(:final game) when !game.isSolved) {
      _startedAt = _elapsed();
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
    if (_run != null) return;
    final run = _run = _Run();
    final idle = Completer<void>();
    final work = ref.read(_workProvider)..add(idle.future);
    final generation = _generation;
    // Leaving right after a tap loses nothing (UIA-024).
    final kept = ref.keepAlive();
    try {
      while (_boardWaits || _hintWaits) {
        final done = _boardWaits
            ? await _save(generation)
            : await _askHint(generation);
        if (!done) break;
      }
      await run.rest?.call();
    } finally {
      work.remove(idle.future);
      idle.complete();
      if (generation == _generation) _run = null;
      kept.close();
    }
  }

  /// The game that the work of [generation] is for, or null after a restart or
  /// the end. Reading [state] carries out a restart that is due, for example
  /// after a sign-in, so the generation is compared again after it.
  CampfirePlay? _playOf(int generation) {
    if (generation != _generation) return null;
    final now = state;
    return generation == _generation && now is CampfirePlay ? now : null;
  }

  /// False when the work has to stop.
  Future<bool> _save(int generation) async {
    final sent = _playOf(generation)?.game.cells;
    if (sent == null) return false;
    _boardWaits = false;
    final CampfireGame saved;
    try {
      saved = await Future.sync(
        () =>
            ref.read(campfireRepositoryProvider).save(_puzzleId, sent, _active),
      );
    } on Object {
      if (_playOf(generation) == null) return false;
      _boardWaits = true;
      _fail(CampfireTrouble.save);
      return false;
    }
    final play = _playOf(generation);
    if (play == null) return false;
    ref.invalidate(campfireTodayProvider);
    if (saved.isSolved) return _finish(saved);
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
    final before = _playOf(generation)?.game.cells;
    if (before == null) return false;
    _hintWaits = false;
    final CampfireGame after;
    try {
      after = await Future.sync(
        () => ref.read(campfireRepositoryProvider).hint(_puzzleId, _active),
      );
    } on Object {
      if (_playOf(generation) == null) return false;
      _fail(CampfireTrouble.hint);
      return false;
    }
    final play = _playOf(generation);
    if (play == null) return false;
    ref.invalidate(campfireTodayProvider);
    if (after.isSolved) return _finish(after);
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
