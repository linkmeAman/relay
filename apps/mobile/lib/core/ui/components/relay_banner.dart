import 'package:material_ui/material_ui.dart';

import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';
import 'relay_button.dart';

enum RelayBannerKind { info, success, warning, error }

/// Inline status banner (`design/11` §3). An icon always accompanies the
/// container color, so status is never color alone (UID-013). It is a live
/// region. The optional action sits on the right, or under the text when the
/// text scale is large or both don't fit on one line; [actionBeside] breaks
/// the text instead and is slimmer, for a page that needs its height. With [actionEnabled] false it keeps its place but
/// can't be used, for example while the action runs.
class RelayBanner extends StatelessWidget {
  const RelayBanner({
    super.key,
    required this.message,
    required this.kind,
    this.actionLabel,
    this.onAction,
    this.actionEnabled = true,
    this.actionBeside = false,
  });

  final String message;
  final RelayBannerKind kind;
  final String? actionLabel;
  final VoidCallback? onAction;
  final bool actionEnabled;
  final bool actionBeside;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final semantic = RelaySemanticColors.of(context);
    final (IconData icon, Color background, Color foreground) = switch (kind) {
      RelayBannerKind.info => (
        Icons.info_rounded,
        scheme.secondaryContainer,
        scheme.onSecondaryContainer,
      ),
      RelayBannerKind.success => (
        Icons.check_circle_rounded,
        semantic.successContainer,
        semantic.onSuccessContainer,
      ),
      RelayBannerKind.warning => (
        Icons.warning_rounded,
        scheme.tertiaryContainer,
        scheme.onTertiaryContainer,
      ),
      RelayBannerKind.error => (
        Icons.error_rounded,
        scheme.errorContainer,
        scheme.onErrorContainer,
      ),
    };
    final text = Text(
      message,
      style: theme.textTheme.bodyMedium?.copyWith(color: foreground),
    );
    final label = actionLabel;
    final action = label == null || onAction == null
        ? null
        : TextButtonTheme(
            data: TextButtonThemeData(
              style: TextButton.styleFrom(foregroundColor: foreground)
                  .merge(TextButtonTheme.of(context).style),
            ),
            child: RelayButton(
              label: label,
              variant: RelayButtonVariant.text,
              onPressed: actionEnabled ? onAction : null,
            ),
          );
    return Semantics(
      liveRegion: true,
      container: true,
      child: Container(
        padding: EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: actionBeside ? RelaySpacing.xs : RelaySpacing.md,
        ),
        decoration: BoxDecoration(
          color: background,
          borderRadius: BorderRadius.circular(RelayRadius.md),
        ),
        child: LayoutBuilder(
          builder: (context, constraints) {
            double textWidth(String value, TextStyle? style) {
              final painter = TextPainter(
                text: TextSpan(text: value, style: style),
                textDirection: Directionality.of(context),
                textScaler: MediaQuery.textScalerOf(context),
              )..layout();
              final width = painter.width;
              painter.dispose();
              return width;
            }

            final stacked =
                MediaQuery.textScalerOf(context).scale(1) > 1.5 ||
                (action != null &&
                    !actionBeside &&
                    textWidth(message, theme.textTheme.bodyMedium) +
                            textWidth(label!, RelayTypography.labelLarge) +
                            RelaySize.icon +
                            RelaySpacing.md +
                            RelaySpacing.sm +
                            RelaySpacing.xl * 2 >
                        constraints.maxWidth);
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              mainAxisSize: MainAxisSize.min,
              children: [
                Row(
                  crossAxisAlignment: action != null && !stacked
                      ? CrossAxisAlignment.center
                      : CrossAxisAlignment.start,
                  children: [
                    Icon(icon, color: foreground, size: RelaySize.icon),
                    const SizedBox(width: RelaySpacing.md),
                    Expanded(child: text),
                    if (action != null && !stacked) ...[
                      const SizedBox(width: RelaySpacing.sm),
                      action,
                    ],
                  ],
                ),
                if (action != null && stacked)
                  Align(
                    alignment: AlignmentDirectional.centerEnd,
                    child: action,
                  ),
              ],
            );
          },
        ),
      ),
    );
  }
}
