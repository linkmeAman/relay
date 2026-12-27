import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_semantic_colors.dart';

/// A titled group of rows (`design/11` §4): an optional titleSmall header in
/// `onSurfaceVariant`, then a `surfaceContainerLow` card (radius `lg`) whose
/// children are separated by `outlineVariant` dividers inset by `lg`.
class RelaySection extends StatelessWidget {
  const RelaySection({super.key, this.title, required this.children});

  final String? title;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final title = this.title;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (title != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(
              RelaySpacing.lg,
              RelaySpacing.lg,
              RelaySpacing.lg,
              RelaySpacing.sm,
            ),
            child: Semantics(
              header: true,
              child: Text(
                title,
                style: theme.textTheme.titleSmall?.copyWith(
                  color: scheme.onSurfaceVariant,
                ),
              ),
            ),
          ),
        Material(
          color: scheme.surfaceContainerLow,
          clipBehavior: Clip.antiAlias,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(RelayRadius.lg),
            side: BorderSide(color: RelaySemanticColors.of(context).cardBorder),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              for (var i = 0; i < children.length; i++) ...[
                if (i > 0)
                  Divider(
                    height: 1,
                    thickness: 1,
                    indent: RelaySpacing.lg,
                    endIndent: RelaySpacing.lg,
                    color: scheme.outlineVariant,
                  ),
                children[i],
              ],
            ],
          ),
        ),
      ],
    );
  }
}
