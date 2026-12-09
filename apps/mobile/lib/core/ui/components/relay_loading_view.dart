import 'package:material_ui/material_ui.dart';

import '../brand/relay_mark.dart';
import '../motion/relay_motion.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// Loading state of an async screen (`design/11` §3, UID-017): a pulsing
/// [RelayMark] (static under reduced motion), a spinner and the label. The
/// label is also the live-region semantics label, so screen readers announce
/// what is loading. [compact] shows only a 20 dp spinner and the label in a
/// row, for inline use.
class RelayLoadingView extends StatelessWidget {
  const RelayLoadingView({
    super.key,
    required this.label,
    this.compact = false,
  });

  final String label;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final text = Text(
      label,
      textAlign: TextAlign.center,
      style: theme.textTheme.bodyMedium?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
    final Widget content;
    if (compact) {
      content = Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          const SizedBox.square(
            dimension: RelaySize.iconDense,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
          const SizedBox(width: RelaySpacing.sm),
          Flexible(child: text),
        ],
      );
    } else {
      content = Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const _PulsingMark(),
          const SizedBox(height: RelaySpacing.lg),
          const SizedBox.square(
            dimension: RelaySize.icon,
            child: CircularProgressIndicator(strokeWidth: 3),
          ),
          const SizedBox(height: RelaySpacing.md),
          text,
        ],
      );
    }
    return Center(
      child: Semantics(
        container: true,
        label: label,
        liveRegion: true,
        excludeSemantics: true,
        child: Padding(
          padding: const EdgeInsets.all(RelaySpacing.lg),
          child: content,
        ),
      ),
    );
  }
}

/// The brand mark pulsing between 40% and full opacity over 900 ms.
class _PulsingMark extends StatefulWidget {
  const _PulsingMark();

  @override
  State<_PulsingMark> createState() => _PulsingMarkState();
}

class _PulsingMarkState extends State<_PulsingMark>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(
    vsync: this,
    duration: RelayMotion.hero,
  );
  late final Animation<double> _opacity = Tween<double>(
    begin: 0.4,
    end: 1,
  ).animate(CurvedAnimation(parent: _controller, curve: RelayMotion.standard));

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (RelayMotion.reduced(context)) {
      _controller
        ..stop()
        ..value = 1;
    } else if (!_controller.isAnimating) {
      _controller.repeat(reverse: true);
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return FadeTransition(
      opacity: _opacity,
      child: const RelayMark(size: RelaySize.illustrationCompact),
    );
  }
}
