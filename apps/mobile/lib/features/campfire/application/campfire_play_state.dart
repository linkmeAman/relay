import '../../../core/errors/relay_failure.dart';
import '../domain/campfire_game.dart';

sealed class CampfireState {
  const CampfireState();
}

class CampfireLoading extends CampfireState {
  const CampfireLoading();
}

class CampfireFailed extends CampfireState {
  const CampfireFailed(this.failure);

  final RelayFailure failure;
}

/// What did not work while the board stayed usable.
enum CampfireTrouble { save, hint }

class CampfirePlay extends CampfireState {
  const CampfirePlay(
    this.game, {
    this.canUndo = false,
    this.hinting = false,
    this.hint,
    this.trouble,
  });

  final CampfireGame game;
  final bool canUndo;

  /// A hint is on its way; the board waits for it.
  final bool hinting;

  /// What the last hint did, until the next change.
  final CampfireHint? hint;
  final CampfireTrouble? trouble;

  /// [hint] and [trouble] are taken as given, also when null.
  CampfirePlay next({
    CampfireGame? game,
    bool? canUndo,
    bool? hinting,
    required CampfireHint? hint,
    required CampfireTrouble? trouble,
  }) => CampfirePlay(
    game ?? this.game,
    canUndo: canUndo ?? this.canUndo,
    hinting: hinting ?? this.hinting,
    hint: hint,
    trouble: trouble,
  );
}
