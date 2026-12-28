import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../application/introduction_controller.dart';

/// Has the introduction read again while the page around it is in sight, so
/// that somebody who was found, or a match, turns up by itself. Only a member's
/// page may hold it (ADR-066). What such a read brings waits while a finger is
/// on the page or the page slides, so that nothing changes under a tap.
class IntroductionWatch extends ConsumerStatefulWidget {
  const IntroductionWatch({super.key, required this.child});

  final Widget child;

  /// The time between two reads.
  static const Duration every = Duration(seconds: 15);

  /// The longest wait after failures in a row.
  static const Duration longest = Duration(minutes: 2);

  @override
  ConsumerState<IntroductionWatch> createState() => _IntroductionWatchState();
}

class _IntroductionWatchState extends ConsumerState<IntroductionWatch> {
  late final AppLifecycleListener _lifecycle;
  Timer? _timer;

  /// Whether this page is the one on top in its place of the bar.
  bool _onTop = false;
  bool _watching = false;
  Duration _wait = IntroductionWatch.every;

  /// Whether a read of this page is under way, also after the app was away.
  bool _looking = false;

  final Set<int> _fingers = {};

  /// The movements of this page, and of the one that comes over it.
  List<Animation<double>> _slides = const [];

  /// Set while this page asks for stillness.
  IntroductionController? _held;

  @override
  void initState() {
    super.initState();
    GestureBinding.instance.pointerRouter.addGlobalRoute(_touched);
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _follow());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Tickers rest in another place of the bar and under a full page.
    _onTop =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    final route = ModalRoute.of(context);
    final slides = [?route?.animation, ?route?.secondaryAnimation];
    if (!listEquals(slides, _slides)) {
      _stopSlides();
      _slides = slides;
      for (final slide in slides) {
        slide.addStatusListener(_slid);
      }
    }
    _keepStill();
    _follow();
  }

  void _stopSlides() {
    for (final slide in _slides) {
      slide.removeStatusListener(_slid);
    }
    _slides = const [];
  }

  void _slid(AnimationStatus _) => _keepStill();

  void _touched(PointerEvent event) {
    switch (event) {
      case PointerDownEvent():
        _fingers.add(event.pointer);
      case PointerUpEvent() || PointerCancelEvent():
        _fingers.remove(event.pointer);
      default:
        return;
    }
    _keepStill();
  }

  /// A tap runs within the event that lifts the finger; what waited shows only
  /// after that.
  void _keepStill() {
    if (_fingers.isNotEmpty || _slides.any((slide) => slide.isAnimating)) {
      if (_held != null) return;
      final controller = ref.read(introductionProvider.notifier);
      controller.hold(this);
      _held = controller;
    } else {
      _held?.release(this);
      _held = null;
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _lifecycle.dispose();
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_touched);
    _stopSlides();
    _held?.release(this);
    super.dispose();
  }

  void _follow() {
    final app = WidgetsBinding.instance.lifecycleState;
    final watching =
        _onTop && (app == null || app == AppLifecycleState.resumed);
    if (!watching) {
      // The end of a touch may never arrive any more.
      _fingers.clear();
      _keepStill();
    }
    if (watching == _watching) return;
    _watching = watching;
    _wait = IntroductionWatch.every;
    _schedule();
  }

  void _schedule() {
    _timer?.cancel();
    _timer = _watching ? Timer(_wait, _look) : null;
  }

  /// Whether nothing lies over the page now. A sheet or a dialog may be about
  /// the person on it, such as a report, and must not lose them.
  bool get _uncovered {
    if (!mounted || !_watching) return false;
    BuildContext? at = context;
    while (at != null) {
      // Asked of the route itself: a sheet that a tap has just opened counts.
      if (!(ModalRoute.of(at)?.isCurrent ?? true)) return false;
      at = at.findAncestorStateOfType<NavigatorState>()?.context;
    }
    return true;
  }

  Future<void> _look() async {
    if (_looking) return; // The one under way sets the next time.
    if (_uncovered) {
      _looking = true;
      final read = await ref
          .read(introductionProvider.notifier)
          .look(wanted: () => _uncovered);
      if (!mounted) return;
      _looking = false;
      _wait = read
          ? IntroductionWatch.every
          : Duration(
              seconds: math.min(
                _wait.inSeconds * 2,
                IntroductionWatch.longest.inSeconds,
              ),
            );
    }
    _schedule();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
