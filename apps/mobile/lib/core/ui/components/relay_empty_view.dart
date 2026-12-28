import 'package:material_ui/material_ui.dart';

import '../brand/relay_illustration.dart';
import '../tokens/relay_layout.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// Empty state of an async screen (`design/11` §3, UID-017): an
/// illustration, a headline, a short message and an optional action.
///
/// The illustration is 160 dp, or 96 dp on short screens (< 560 dp) or at
/// text scales above 1.5. [RelayEmptyView.icon] keeps the G2 icon look until
/// P3–P5 move every screen to illustrations.
class RelayEmptyView extends StatelessWidget {
  /// The v2 API takes an [illustration]; the G2 `icon` parameter still works
  /// until P3–P5 move every screen over.
  const RelayEmptyView({
    super.key,
    this.illustration,
    @Deprecated('v2: use illustration, or RelayEmptyView.icon') this.icon,
    required this.title,
    this.message,
    this.action,
    this.liveRegion = false,
  }) : assert(
         illustration != null || icon != null,
         'RelayEmptyView needs an illustration',
       );

  /// The G2 look: an icon instead of an illustration.
  const RelayEmptyView.icon({
    super.key,
    required IconData this.icon,
    required this.title,
    this.message,
    this.action,
    this.liveRegion = false,
  }) : illustration = null;

  final RelayIllustrationKind? illustration;
  final IconData? icon;
  final String title;
  final String? message;
  final Widget? action;

  /// Whether a screen reader says the words by itself.
  final bool liveRegion;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final compact =
        MediaQuery.sizeOf(context).height < RelayLayout.compactHeight ||
        MediaQuery.textScalerOf(context).scale(1) > 1.5;
    final kind = illustration;
    final Widget art = kind != null
        ? RelayIllustration(
            kind: kind,
            size: compact
                ? RelaySize.illustrationCompact
                : RelaySize.illustration,
          )
        : Icon(
            icon,
            size: RelaySpacing.gap([RelaySpacing.xxl, RelaySpacing.lg]),
            color: scheme.onSurfaceVariant,
          );
    return Semantics(
      container: true,
      liveRegion: liveRegion,
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.xl,
          vertical: RelaySpacing.xl,
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            ExcludeSemantics(child: art),
            const SizedBox(height: RelaySpacing.xl),
            Text(
              title,
              style: theme.textTheme.headlineMedium,
              textAlign: TextAlign.center,
            ),
            if (message != null) ...[
              const SizedBox(height: RelaySpacing.sm),
              Text(
                message!,
                style: theme.textTheme.bodyLarge?.copyWith(
                  color: scheme.onSurfaceVariant,
                ),
                textAlign: TextAlign.center,
              ),
            ],
            if (action != null) ...[
              const SizedBox(height: RelaySpacing.xl),
              action!,
            ],
          ],
        ),
      ),
    );
  }
}
