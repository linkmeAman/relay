import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// True when words need so much room that things stand below each other.
bool isLargeText(BuildContext context) =>
    MediaQuery.textScalerOf(context).scale(1) > 1.3;

/// [chosen] marks the answer given before, which can still be changed.
typedef ButtonSpec = ({String label, bool chosen, VoidCallback? onPressed});

/// Two answers of the same weight. An answer never moves them: they stand side
/// by side only when both words fit with the tick that a chosen one gets, else
/// below each other from the start. "No" stays on the left and "yes" on the
/// right in every language, so that they match the direction of the swipe in
/// the deck.
class EqualButtons extends StatelessWidget {
  const EqualButtons({super.key, required this.no, required this.yes});

  final ButtonSpec no;
  final ButtonSpec yes;

  static const double _side = RelaySpacing.md;

  /// Room that a button needs beside its label.
  static const double _beside =
      _side * 2 + RelaySize.iconDense + RelaySpacing.sm;

  @override
  Widget build(BuildContext context) {
    // Merged, so that "selected" is read with the button it belongs to.
    Widget button(ButtonSpec spec) => MergeSemantics(
      child: Semantics(
        selected: spec.chosen ? true : null,
        child: RelayButton(
          label: spec.label,
          icon: spec.chosen ? Icons.check_rounded : null,
          onPressed: spec.onPressed,
          variant: spec.chosen
              ? RelayButtonVariant.primary
              : RelayButtonVariant.outlined,
          size: RelayButtonSize.large,
          expand: true,
        ),
      ),
    );
    final theme = Theme.of(context);
    // The words are in the middle, so the sides can be narrow.
    const narrow = ButtonStyle(
      padding: WidgetStatePropertyAll(
        EdgeInsets.symmetric(horizontal: _side, vertical: RelaySpacing.sm),
      ),
    );
    return FilledButtonTheme(
      data: FilledButtonThemeData(
        style: narrow.merge(theme.filledButtonTheme.style),
      ),
      child: OutlinedButtonTheme(
        data: OutlinedButtonThemeData(
          style: narrow.merge(theme.outlinedButtonTheme.style),
        ),
        child: LayoutBuilder(
          builder: (context, constraints) {
            final half = (constraints.maxWidth - RelaySpacing.sm) / 2;
            final label = math.max(
              _widthOf(context, no.label),
              _widthOf(context, yes.label),
            );
            if (label + _beside > half) {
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
              children: [
                Expanded(child: button(no)),
                const SizedBox(width: RelaySpacing.sm),
                Expanded(child: button(yes)),
              ],
            );
          },
        ),
      ),
    );
  }

  static double _widthOf(BuildContext context, String label) {
    final painter = TextPainter(
      // The size of a large button.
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
