import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

/// Three named steps; callers supply localized state descriptions.
class RelayJourney extends StatelessWidget {
  const RelayJourney({
    super.key,
    required this.steps,
    required this.step,
    required this.doneLabel,
    required this.nowLabel,
    required this.upcomingLabel,
  }) : assert(step >= 1 && step <= 3);

  final List<String> steps;
  final int step;
  final String doneLabel;
  final String nowLabel;
  final String upcomingLabel;

  static const Widget _none = SizedBox.shrink();

  @override
  Widget build(BuildContext context) {
    assert(steps.length == 3, 'A journey needs three steps');
    final colors = RelaySemanticColors.of(context);
    final scheme = Theme.of(context).colorScheme;
    return LayoutBuilder(
      builder: (context, constraints) {
        final vertical =
            MediaQuery.textScalerOf(context).scale(1) >=
                RelayLayout.stackTextScale ||
            constraints.maxWidth / 3 < 88;
        final line = Padding(
          padding: const EdgeInsetsDirectional.only(start: 13),
          child: VerticalDivider(width: 2, thickness: 2, color: scheme.outline),
        );
        Widget item(int index) {
          final done = index + 1 < step;
          final now = index + 1 == step;
          final pair = done ? colors.stepDone : colors.stepNow;
          final marker = Container(
            width: 28,
            height: 28,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: done || now ? pair.fill : scheme.surface,
              border: Border.all(
                color: now
                    ? pair.on
                    : done
                    ? pair.fill
                    : scheme.outline,
              ),
            ),
            child: done
                ? Icon(Icons.check, size: 18, color: pair.on)
                : Text(
                    '${index + 1}',
                    textScaler: TextScaler.noScaling,
                    style: TextStyle(
                      color: now ? pair.on : scheme.onSurfaceVariant,
                    ),
                  ),
          );
          return Semantics(
            label:
                '${steps[index]}, ${done
                    ? doneLabel
                    : now
                    ? nowLabel
                    : upcomingLabel}',
            excludeSemantics: true,
            child: vertical
                ? Stack(
                    children: [
                      // Half a line above and half below, so that the lines
                      // reach the circle beside a label of any height.
                      Positioned.fill(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Expanded(child: index > 0 ? line : _none),
                            Expanded(child: index < 2 ? line : _none),
                          ],
                        ),
                      ),
                      Row(
                        children: [
                          marker,
                          const SizedBox(width: RelaySpacing.sm),
                          Expanded(child: Text(steps[index])),
                        ],
                      ),
                    ],
                  )
                : Column(
                    crossAxisAlignment: CrossAxisAlignment.center,
                    children: [
                      marker,
                      const SizedBox(height: RelaySpacing.sm),
                      Text(steps[index], textAlign: TextAlign.center),
                    ],
                  ),
          );
        }

        if (vertical) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              for (var i = 0; i < 3; i++) ...[
                if (i > 0) SizedBox(height: RelaySpacing.lg, child: line),
                item(i),
              ],
            ],
          );
        }
        return Stack(
          children: [
            PositionedDirectional(
              start: constraints.maxWidth / 6,
              end: constraints.maxWidth / 6,
              top: 13,
              child: Divider(height: 2, thickness: 2, color: scheme.outline),
            ),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [for (var i = 0; i < 3; i++) Expanded(child: item(i))],
            ),
          ],
        );
      },
    );
  }
}
