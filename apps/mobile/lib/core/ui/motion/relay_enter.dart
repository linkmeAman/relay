import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';
import 'relay_motion.dart';

/// One-shot fade-and-rise for a new list item, e.g. a sent bubble: it rises
/// 8 dp and fades in over `RelayMotion.short` with the `enter` curve
/// (`design/10` §9). Instant under reduced motion (UID-012), or when
/// [animate] is false (items that were already there).
class RelayEnter extends StatefulWidget {
  const RelayEnter({super.key, required this.child, this.animate = true});

  final Widget child;
  final bool animate;

  @override
  State<RelayEnter> createState() => _RelayEnterState();
}

class _RelayEnterState extends State<RelayEnter>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(
    vsync: this,
    duration: RelayMotion.short,
  );
  late final CurvedAnimation _curved = CurvedAnimation(
    parent: _controller,
    curve: RelayMotion.enter,
  );
  bool _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!widget.animate || RelayMotion.reduced(context)) {
      _controller
        ..stop()
        ..value = 1;
    } else if (!_started) {
      _controller.forward();
    }
    _started = true;
  }

  @override
  void dispose() {
    _curved.dispose();
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final curved = _curved;
    return AnimatedBuilder(
      animation: curved,
      child: widget.child,
      builder: (context, child) => Opacity(
        opacity: curved.value,
        child: Transform.translate(
          offset: Offset(0, (1 - curved.value) * RelaySpacing.sm),
          child: child,
        ),
      ),
    );
  }
}
