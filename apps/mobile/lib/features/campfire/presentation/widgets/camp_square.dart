import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../domain/campfire_game.dart';

const IconData campfireIcon = Icons.local_fire_department_rounded;

/// What stands on one square of the board. Screen readers get it from the
/// board.
class CampSquare extends StatelessWidget {
  const CampSquare({
    super.key,
    required this.cell,
    required this.side,
    this.wrong = false,
    this.focused = false,
  });

  final FireCell cell;
  final double side;

  /// The fire breaks a rule: it gets a ring and an error icon.
  final bool wrong;

  /// The keyboard stands here.
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return SizedBox.square(
      dimension: side,
      child: Stack(
        alignment: Alignment.center,
        children: [
          if (focused)
            Positioned.fill(
              child: Container(
                margin: const EdgeInsets.all(RelaySize.campEdge),
                decoration: BoxDecoration(
                  border: Border.all(
                    color: RelaySemanticColors.of(context).focusRing,
                    width: 3,
                  ),
                ),
              ),
            ),
          if (wrong)
            Container(
              width: side * 0.76,
              height: side * 0.76,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                border: Border.all(color: scheme.error, width: 2),
              ),
            ),
          switch (cell) {
            FireCell.empty => const SizedBox.shrink(),
            FireCell.mark => Icon(
              Icons.close_rounded,
              size: side * 0.42,
              color: scheme.onSurfaceVariant,
            ),
            FireCell.fire => Icon(
              campfireIcon,
              size: side * (wrong ? 0.5 : 0.6),
              color: scheme.primary,
            ),
          },
          if (wrong)
            Positioned(
              top: side * 0.06,
              right: side * 0.06,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: scheme.onError,
                  shape: BoxShape.circle,
                ),
                child: Icon(
                  Icons.error_rounded,
                  size: side * 0.36,
                  color: scheme.error,
                ),
              ),
            ),
        ],
      ),
    );
  }
}
