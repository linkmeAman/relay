import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../application/introduction_controller.dart';

/// Has the introduction read again while the page around it is in sight, so
/// that somebody who was found, or a match, turns up by itself. Only a member's
/// page may hold it (ADR-066).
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

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _follow());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Tickers rest in another place of the bar and under a full page.
    _onTop =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    _follow();
  }

  @override
  void dispose() {
    _timer?.cancel();
    _lifecycle.dispose();
    super.dispose();
  }

  void _follow() {
    final app = WidgetsBinding.instance.lifecycleState;
    final watching =
        _onTop && (app == null || app == AppLifecycleState.resumed);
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
      if (!(ModalRoute.isCurrentOf(at) ?? true)) return false;
      at = at.findAncestorStateOfType<NavigatorState>()?.context;
    }
    return true;
  }

  Future<void> _look() async {
    if (_uncovered) {
      final read = await ref
          .read(introductionProvider.notifier)
          .look(wanted: () => _uncovered);
      if (!mounted) return;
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
