import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// True when words need so much room that things stand below each other.
bool isLargeText(BuildContext context) =>
    MediaQuery.textScalerOf(context).scale(1) > 1.3;

/// [chosen] marks the answer given before, which can still be changed.
/// [explanation] says what the answer leads to.
typedef ButtonSpec = ({
  String label,
  String? explanation,
  IconData icon,
  bool chosen,
  VoidCallback? onPressed,
});

/// Two answers of the same weight, side by side when their labels fit.
/// "No" stays on the left and "yes" on the right in every language, so that
/// they match the direction of the swipe in the deck.
class EqualButtons extends StatelessWidget {
  const EqualButtons({super.key, required this.no, required this.yes});

  final ButtonSpec no;
  final ButtonSpec yes;

  /// Room that a button needs beside its label.
  static const double _sides = RelaySpacing.xl * 2;
  static const double _icon = RelaySize.iconDense + RelaySpacing.sm;

  @override
  Widget build(BuildContext context) {
    // Merged, so that "selected" is read with the button it belongs to.
    Widget button(ButtonSpec spec, {bool icon = true}) => MergeSemantics(
      child: Semantics(
        selected: spec.chosen ? true : null,
        child: RelayButton(
          label: spec.label,
          explanation: spec.explanation,
          icon: spec.chosen
              ? Icons.check_rounded
              : icon
              ? spec.icon
              : null,
          onPressed: spec.onPressed,
          variant: spec.chosen
              ? RelayButtonVariant.primary
              : RelayButtonVariant.tonal,
          size: RelayButtonSize.large,
          expand: true,
        ),
      ),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        final half = (constraints.maxWidth - RelaySpacing.sm) / 2 - _sides;
        final label = math.max(
          _widthOf(context, no.label),
          _widthOf(context, yes.label),
        );
        final icons = label + _icon <= half;
        // A narrow phone loses the icons first; then the buttons stack. The
        // tick of a chosen one is never lost.
        if (label > half || (!icons && (no.chosen || yes.chosen))) {
          return Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              button(yes),
              const SizedBox(height: RelaySpacing.md),
              button(no),
            ],
          );
        }
        return Row(
          textDirection: TextDirection.ltr,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(child: button(no, icon: icons)),
            const SizedBox(width: RelaySpacing.sm),
            Expanded(child: button(yes, icon: icons)),
          ],
        );
      },
    );
  }

  static double _widthOf(BuildContext context, String label) {
    final painter = TextPainter(
      // One step larger than the button's own style: a little to spare.
      text: TextSpan(
        text: label,
        style: Theme.of(context).textTheme.titleMedium,
      ),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    )..layout();
    final width = painter.width;
    painter.dispose();
    return width;
  }
}
