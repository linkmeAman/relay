import 'package:material_ui/material_ui.dart';

import '../../core/ui/tokens/relay_spacing.dart';

/// The tiles over the chats: side by side, or one under the other when large
/// text or a narrow screen leaves too little room for their words.
class TodayStrip extends StatelessWidget {
  const TodayStrip({super.key, required this.tiles});

  final List<Widget> tiles;

  /// The least width a tile needs at normal text size.
  static const double _tileWidth = 148;

  @override
  Widget build(BuildContext context) {
    final scale = MediaQuery.textScalerOf(context).scale(16) / 16;
    return Padding(
      padding: const EdgeInsets.only(top: RelaySpacing.sm),
      child: LayoutBuilder(
        builder: (context, constraints) {
          final each =
              (constraints.maxWidth - RelaySpacing.md * (tiles.length - 1)) /
              tiles.length;
          if (each < _tileWidth * scale) {
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              mainAxisSize: MainAxisSize.min,
              spacing: RelaySpacing.md,
              children: tiles,
            );
          }
          return IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: RelaySpacing.md,
              children: [for (final tile in tiles) Expanded(child: tile)],
            ),
          );
        },
      ),
    );
  }
}
