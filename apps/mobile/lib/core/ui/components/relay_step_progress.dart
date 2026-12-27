import 'package:material_ui/material_ui.dart';

import '../motion/relay_motion.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

/// Segmented progress of a multi-step flow (`design/11` §4): [count] pill
/// segments, 4 dp tall with `xs` gaps; done, current and upcoming segments use their respective theme roles. The fill animates over `medium` (instant
/// under reduced motion). Screen readers hear [semanticsLabel], e.g.
/// "Step 2 of 3".
class RelayStepProgress extends StatelessWidget {
  const RelayStepProgress({
    super.key,
    required this.step,
    required this.count,
    required this.semanticsLabel,
  });

  /// 1-based current step.
  final int step;
  final int count;
  final String semanticsLabel;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final duration = RelayMotion.of(context, RelayMotion.medium);
    final colors = RelaySemanticColors.of(context);
    return Semantics(
      label: semanticsLabel,
      excludeSemantics: true,
      child: Row(
        children: [
          for (var i = 0; i < count; i++) ...[
            if (i > 0) const SizedBox(width: RelaySpacing.xs),
            Expanded(
              child: ClipRRect(
                borderRadius: BorderRadius.circular(RelaySize.stepSegment),
                child: Container(
                  height: RelaySize.stepSegment,
                  color: i == step - 1
                      ? colors.stepNow.fill
                      : scheme.outlineVariant,
                  alignment: AlignmentDirectional.centerStart,
                  child: AnimatedFractionallySizedBox(
                    duration: duration,
                    curve: RelayMotion.standard,
                    widthFactor: i < step - 1 ? 1 : 0,
                    heightFactor: 1,
                    alignment: AlignmentDirectional.centerStart,
                    child: ColoredBox(color: colors.stepDone.fill),
                  ),
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
