import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/semantics.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_pictures.dart';
import '../../domain/taste_models.dart';
import 'deck_notes.dart';
import 'taste_picture.dart';

/// When a drag becomes an answer. Starting values, to be tuned by hand.
abstract final class SwipeRules {
  /// Share of the card's width after which letting go counts.
  static const double distance = 0.35;

  /// A flick counts from this speed (dp per second) and this distance.
  static const double flickSpeed = 700;
  static const double flickDistance = RelaySpacing.xl;

  /// Drags that begin this close to a screen edge belong to system back, also
  /// on phones that report no gesture area.
  static const double edge = RelaySpacing.xl;

  /// Tilt at a full card width of travel, in radians.
  static const double tilt = 0.12;

  /// A leaving card travels this many card widths.
  static const double exit = 1.35;

  /// Size of the waiting card before it comes forward.
  static const double waitingScale = 0.95;
}

/// A card on its way out. Each has its own clock, so the next card is free at
/// once, however fast the swipes come.
class _Leaving {
  _Leaving({
    required this.card,
    required this.answer,
    required this.from,
    required this.lead,
    required this.clock,
  });

  final TasteCard card;
  final TasteAnswer answer;

  /// Where the card was let go.
  final double from;

  /// How far the card behind had already come forward by then.
  final double lead;
  final AnimationController clock;

  double get side => switch (answer) {
    TasteAnswer.like => 1,
    TasteAnswer.pass => -1,
    TasteAnswer.skip || TasteAnswer.none => 0,
  };

  double place(double width) {
    final curve = from == 0 ? RelayMotion.exit : RelayMotion.standard;
    final target = side * width * SwipeRules.exit;
    return from + (target - from) * curve.transform(clock.value);
  }
}

/// The stack of cards. Buttons, drags and screen-reader actions all end in one
/// place, and every answer belongs to the card on top at that moment.
///
/// - One gesture gives at most one answer. The next card accepts a drag while
///   earlier cards are still leaving.
/// - A second tap on a button (or screen-reader action) within
///   [RelayMotion.medium] counts as a double tap and is ignored.
/// - Undo works at any time, also while the card is still leaving.
class SwipeDeck extends ConsumerStatefulWidget {
  const SwipeDeck({
    super.key,
    required this.read,
    required this.onAnswer,
    required this.onUndo,
    required this.onFinished,
    required this.onShowSkipped,
    this.onBusy,
    this.scrolls = false,
    this.autoFinish = true,
    this.lastNote,
  });

  /// The deck as it is now, also right after an answer.
  final TasteDeck Function() read;
  final ValueChanged<TasteAnswer> onAnswer;

  /// Takes back the last step and returns what it was.
  final TasteAnswer? Function() onUndo;

  /// Called by itself after the last card, unless some were skipped.
  final VoidCallback onFinished;
  final VoidCallback onShowSkipped;

  /// Whether a drag or a card animation is currently running.
  final ValueChanged<bool>? onBusy;

  /// Whether the page around it scrolls and so needs the upright movements.
  final bool scrolls;
  final bool autoFinish;

  /// What comes next, under the words for the last card.
  final String? lastNote;

  @override
  ConsumerState<SwipeDeck> createState() => SwipeDeckState();
}

class SwipeDeckState extends ConsumerState<SwipeDeck>
    with TickerProviderStateMixin {
  late final AnimationController _return = AnimationController(vsync: this)
    ..addListener(_onReturn)
    ..addStatusListener((_) => _syncBusy());

  /// How far the top card is from its place.
  final ValueNotifier<double> _dx = ValueNotifier(0);
  double _returnFrom = 0;
  double _width = 1;
  bool _startedInside = false;
  bool _dragging = false;
  bool _past = false;
  bool _reportedBusy = false;

  /// Oldest first; the oldest is drawn on top.
  final List<_Leaving> _leaving = [];

  /// The card that made room for the present top card, while it leaves.
  _Leaving? _ahead;

  /// Runs for a moment after a tap, to tell a double tap from two answers.
  Timer? _tapLock;

  TasteDeck get _deck => widget.read();
  double get _threshold => _width * SwipeRules.distance;

  /// Nobody judges a picture that is not there.
  bool get _ready {
    final card = _deck.current;
    return card != null &&
        ref.read(tastePictureProvider(card.picture)).hasValue;
  }

  @override
  void dispose() {
    _tapLock?.cancel();
    for (final leaving in _leaving) {
      leaving.clock.dispose();
    }
    _return.dispose();
    _dx.dispose();
    if (_reportedBusy) {
      _reportedBusy = false;
      final onBusy = widget.onBusy;
      if (onBusy != null) {
        WidgetsBinding.instance.addPostFrameCallback((_) => onBusy(false));
      }
    }
    super.dispose();
  }

  bool get _busy => _dragging || _leaving.isNotEmpty || _return.isAnimating;

  void _syncBusy() {
    final busy = _busy;
    if (busy == _reportedBusy) return;
    _reportedBusy = busy;
    widget.onBusy?.call(busy);
  }

  /// The answer of a button or a screen-reader action.
  void answer(TasteAnswer answer) {
    if (_deck.current == null ||
        (answer != TasteAnswer.skip && !_ready) ||
        !_freeToTap()) {
      return;
    }
    _answer(answer, RelayMotion.medium);
  }

  /// The way on after the last card.
  void finish() {
    if (_deck.finished && _freeToTap()) widget.onFinished();
  }

  /// The other way on, back to the skipped cards.
  void showSkipped() {
    if (_deck.finished && _freeToTap()) widget.onShowSkipped();
  }

  bool _freeToTap() {
    if (_tapLock?.isActive ?? false) return false;
    _tapLock = Timer(RelayMotion.medium, () {});
    return true;
  }

  void _answer(TasteAnswer answer, Duration duration) {
    final card = _deck.current;
    if (card == null || (answer != TasteAnswer.skip && !_ready)) return;
    final from = _dx.value;
    final leaving = _Leaving(
      card: card,
      answer: answer,
      from: from,
      lead: _pull(from),
      // Keeps its real length when the phone removes animations: Flutter would
      // otherwise run the allowed short fade twenty times faster, unseen.
      clock: AnimationController(
        vsync: this,
        animationBehavior: AnimationBehavior.preserve,
        duration: RelayMotion.of(context, duration, fade: true),
      ),
    );
    _return.stop();
    _dragging = false;
    _past = false;
    _dx.value = 0;
    setState(() {
      _leaving.add(leaving);
      _ahead = leaving;
    });
    _syncBusy();
    widget.onAnswer(answer);
    leaving.clock
      ..addStatusListener((status) {
        if (status.isCompleted) _onGone(leaving);
      })
      ..forward();
  }

  void _onGone(_Leaving leaving) {
    _remove(leaving);
    // After a like the person first gets the time to add a word.
    if (widget.autoFinish &&
        _deck.finished &&
        _deck.skipped.isEmpty &&
        leaving.card.id == _deck.last?.cardId &&
        leaving.answer != TasteAnswer.like) {
      widget.onFinished();
    }
  }

  void _remove(_Leaving leaving) {
    setState(() {
      _leaving.remove(leaving);
      if (_ahead == leaving) _ahead = null;
    });
    leaving.clock.dispose();
    _syncBusy();
  }

  void undo() {
    final was = widget.onUndo();
    if (was == null) return;
    _tapLock?.cancel();
    _return.stop();
    _dragging = false;
    final still = RelayMotion.reduced(context);
    // On its way out the card turns round where it is.
    final onTheWay = _leaving
        .where((leaving) => leaving.card.id == _deck.current?.id)
        .firstOrNull;
    if (onTheWay != null) {
      _dx.value = still ? 0 : onTheWay.place(_width);
      _remove(onTheWay);
    } else {
      final side = switch (was) {
        TasteAnswer.like => 1.0,
        TasteAnswer.pass => -1.0,
        TasteAnswer.skip || TasteAnswer.none => 0.0,
      };
      _dx.value = still ? 0 : side * _width * SwipeRules.exit;
    }
    setState(() => _ahead = null);
    _settle(RelayMotion.medium);
    _syncBusy();
  }

  /// How far the card behind has come forward at this distance, 0 to 1.
  double _pull(double dx) => (dx.abs() / _threshold).clamp(0, 1);

  void _settle(Duration duration) {
    _returnFrom = _dx.value;
    _past = false;
    if (_returnFrom == 0) return;
    _return.duration = RelayMotion.of(context, duration);
    _return.forward(from: 0);
  }

  void _onReturn() {
    if (_dragging) return;
    _dx.value =
        _returnFrom * (1 - RelayMotion.standard.transform(_return.value));
  }

  // ---- Dragging ----

  void _onDown(DragDownDetails details) {
    final insets = MediaQuery.systemGestureInsetsOf(context);
    final x = details.globalPosition.dx;
    final right = MediaQuery.sizeOf(context).width - x;
    _startedInside =
        x >= math.max(insets.left, SwipeRules.edge) &&
        right >= math.max(insets.right, SwipeRules.edge);
  }

  void _onStart(DragStartDetails details) {
    if (!_startedInside || !_ready) return;
    _return.stop();
    _dragging = true;
    _syncBusy();
  }

  void _onUpdate(DragUpdateDetails details) {
    if (!_dragging) return;
    _dx.value += details.delta.dx;
    final past = _dx.value.abs() >= _threshold;
    if (past && !_past) unawaited(RelayHaptics.selection());
    _past = past;
  }

  void _onEnd(DragEndDetails details) {
    if (!_dragging) return;
    final dx = _dx.value;
    final speed = (details.primaryVelocity ?? 0) * dx.sign;
    final flicked =
        speed > SwipeRules.flickSpeed && dx.abs() > SwipeRules.flickDistance;
    final thrownBack = speed < -SwipeRules.flickSpeed;
    if (_deck.current != null &&
        _ready &&
        (flicked || (dx.abs() >= _threshold && !thrownBack))) {
      _answer(dx > 0 ? TasteAnswer.like : TasteAnswer.pass, RelayMotion.short);
    } else {
      _onCancel();
    }
  }

  void _onCancel() {
    if (!_dragging) return;
    _dragging = false;
    _settle(RelayMotion.short);
    _syncBusy();
  }

  // ---- Drawing ----

  Widget _placed(double dx, bool still, Widget child) => Transform.translate(
    offset: Offset(dx, 0),
    child: Transform.rotate(
      angle: still ? 0 : dx / _width * SwipeRules.tilt,
      child: child,
    ),
  );

  Widget _buildLeaving(_Leaving leaving, bool still) => IgnorePointer(
    key: ValueKey('leaving-${leaving.card.id}'),
    child: ExcludeSemantics(
      child: AnimatedBuilder(
        animation: leaving.clock,
        child: _Stamped(
          face: CardFace(leaving.card),
          answer: leaving.answer,
          strength: const AlwaysStoppedAnimation(1),
        ),
        builder: (context, child) => Opacity(
          opacity: still || leaving.side == 0 ? 1 - leaving.clock.value : 1,
          child: _placed(
            still ? leaving.from : leaving.place(_width),
            still,
            child!,
          ),
        ),
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final still = RelayMotion.reduced(context);
    final card = _deck.current;
    final next = _deck.next;
    final ahead = _ahead;
    return LayoutBuilder(
      builder: (context, constraints) {
        _width = constraints.maxWidth;
        final stack = Stack(
          fit: StackFit.expand,
          clipBehavior: Clip.none,
          children: [
            if (card == null) ExcludeSemantics(child: DeckEnd(widget.lastNote)),
            if (next != null)
              ExcludeSemantics(
                child: AnimatedBuilder(
                  animation: _dx,
                  child: CardFace(next, key: const ValueKey('next-card')),
                  builder: (context, child) => _Waiting(
                    progress: still ? 1 : _pull(_dx.value),
                    child: child!,
                  ),
                ),
              ),
            if (card != null)
              AnimatedBuilder(
                animation: Listenable.merge([_dx, ahead?.clock]),
                child: _DragStamp(
                  dx: _dx,
                  threshold: () => _threshold,
                  card: card,
                ),
                builder: (context, child) => _Waiting(
                  progress: still || ahead == null
                      ? 1
                      : ahead.lead + (1 - ahead.lead) * ahead.clock.value,
                  child: _placed(_dx.value, still, child!),
                ),
              ),
            for (final leaving in _leaving.reversed)
              _buildLeaving(leaving, still),
          ],
        );
        return Semantics(
          container: true,
          // Reads the next card aloud. Android has given up announcements
          // (`MediaQuery.supportsAnnounce` is false there), so the card is a
          // live region instead.
          liveRegion: true,
          label: card == null
              ? [l10n.tasteLastCard, ?widget.lastNote].join(' ')
              : l10n.tasteReadPicture(card.description),
          value: l10n.tastePosition(_deck.position, _deck.cards.length),
          customSemanticsActions: {
            if (card != null) ...{
              CustomSemanticsAction(label: l10n.tasteLike): () =>
                  answer(TasteAnswer.like),
              CustomSemanticsAction(label: l10n.tasteNotForMe): () =>
                  answer(TasteAnswer.pass),
              CustomSemanticsAction(label: l10n.tasteSkip): () =>
                  answer(TasteAnswer.skip),
            },
            if (_deck.canUndo)
              CustomSemanticsAction(label: l10n.tasteUndo): undo,
          },
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            excludeFromSemantics: true,
            onHorizontalDragDown: _onDown,
            onHorizontalDragStart: _onStart,
            onHorizontalDragUpdate: _onUpdate,
            onHorizontalDragEnd: _onEnd,
            onHorizontalDragCancel: _onCancel,
            // Takes part so that an upright movement wins and nothing happens.
            onVerticalDragStart: widget.scrolls ? null : (_) {},
            child: stack,
          ),
        );
      },
    );
  }
}

/// The card behind: a little smaller and lower, coming forward with [progress].
class _Waiting extends StatelessWidget {
  const _Waiting({required this.progress, required this.child});

  final double progress;
  final Widget child;

  @override
  Widget build(BuildContext context) => Transform.translate(
    offset: Offset(0, RelaySpacing.sm * (1 - progress)),
    child: Transform.scale(
      alignment: Alignment.bottomCenter,
      scale: SwipeRules.waitingScale + (1 - SwipeRules.waitingScale) * progress,
      child: child,
    ),
  );
}

/// The top card with the word that belongs to the present drag.
class _DragStamp extends StatelessWidget {
  const _DragStamp({
    required this.dx,
    required this.threshold,
    required this.card,
  });

  final ValueNotifier<double> dx;
  final double Function() threshold;
  final TasteCard card;

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<double>(
      valueListenable: dx,
      child: CardFace(card, key: const ValueKey('top-card')),
      builder: (context, x, child) => _Stamped(
        face: child!,
        answer: x < 0 ? TasteAnswer.pass : TasteAnswer.like,
        strength: AlwaysStoppedAnimation((x.abs() / threshold()).clamp(0, 1)),
      ),
    );
  }
}

class _Stamped extends StatelessWidget {
  const _Stamped({
    required this.face,
    required this.answer,
    required this.strength,
  });

  final Widget face;
  final TasteAnswer answer;
  final Animation<double> strength;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final liked = RelaySemanticColors.of(context).stepDone;
    final l10n = AppLocalizations.of(context);
    final (label, icon, ground, colour) = switch (answer) {
      TasteAnswer.like => (
        l10n.tasteLike,
        Icons.sentiment_very_satisfied_rounded,
        liked.fill,
        liked.on,
      ),
      TasteAnswer.pass => (
        l10n.tasteNotForMe,
        Icons.close_rounded,
        scheme.inverseSurface,
        scheme.onInverseSurface,
      ),
      TasteAnswer.skip || TasteAnswer.none => (
        l10n.tasteSkip,
        Icons.arrow_forward_rounded,
        scheme.surfaceContainerHigh,
        scheme.onSurface,
      ),
    };
    return Stack(
      fit: StackFit.expand,
      children: [
        face,
        if (strength.value > 0)
          Center(
            child: FadeTransition(
              key: const ValueKey('stamp'),
              opacity: strength,
              child: DecoratedBox(
                decoration: ShapeDecoration(
                  color: ground,
                  shape: const StadiumBorder(),
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: RelaySpacing.xl,
                    vertical: RelaySpacing.md,
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(icon, color: colour, size: RelaySize.icon),
                      const SizedBox(width: RelaySpacing.sm),
                      Flexible(
                        child: Text(
                          label,
                          style: theme.textTheme.titleLarge?.copyWith(
                            color: colour,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}
