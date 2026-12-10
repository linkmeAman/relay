import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';
import 'relay_mark.dart';

/// "relay" in Sora 700 at [height], optionally with the [RelayMark] glyph to
/// its left (`design/10` §10). Both use the theme's `primary` for the mark and
/// `onSurface` for the word.
class RelayWordmark extends StatelessWidget {
  const RelayWordmark({super.key, required this.height, this.withMark = true});

  final double height;
  final bool withMark;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final l10n = AppLocalizations.of(context);
    return Semantics(
      label: l10n.appTitle,
      excludeSemantics: true,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (withMark) ...[
            RelayMark(size: height, tight: true),
            const SizedBox(width: RelaySpacing.sm),
          ],
          Text(
            l10n.brandWordmark,
            textScaler: TextScaler.noScaling,
            style: TextStyle(
              fontFamily: RelayTypography.display,
              fontWeight: FontWeight.w700,
              fontSize: height,
              height: 1,
              letterSpacing: -0.02 * height,
              color: scheme.onSurface,
            ),
          ),
        ],
      ),
    );
  }
}
