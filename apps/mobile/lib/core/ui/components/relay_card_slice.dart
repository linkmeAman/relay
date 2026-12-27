import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

/// One row's part of the single card around a list that is built row by row
/// (`design/11` §4): the look of a `RelaySection`, for a `ListView.builder`.
/// Every slice draws the side edges, the first and the last one also round the
/// card, and all but the first start with a divider.
class RelayCardSlice extends StatelessWidget {
  const RelayCardSlice({
    super.key,
    required this.index,
    required this.length,
    required this.child,
  }) : assert(index >= 0 && index < length, 'No such row');

  final int index;

  /// How many rows the card has.
  final int length;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final first = index == 0;
    final last = index == length - 1;
    final edge = BorderSide(color: RelaySemanticColors.of(context).cardBorder);
    const corner = Radius.circular(RelayRadius.lg);
    final radius = BorderRadius.vertical(
      top: first ? corner : Radius.zero,
      bottom: last ? corner : Radius.zero,
    );
    return DecoratedBox(
      position: DecorationPosition.foreground,
      decoration: BoxDecoration(
        borderRadius: radius,
        border: Border(
          left: edge,
          right: edge,
          top: first ? edge : BorderSide.none,
          bottom: last ? edge : BorderSide.none,
        ),
      ),
      child: Material(
        color: scheme.surfaceContainerLow,
        clipBehavior: Clip.antiAlias,
        borderRadius: radius,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            if (!first)
              Divider(
                height: 1,
                thickness: 1,
                indent: RelaySpacing.lg,
                endIndent: RelaySpacing.lg,
                color: scheme.outlineVariant,
              ),
            child,
          ],
        ),
      ),
    );
  }
}
