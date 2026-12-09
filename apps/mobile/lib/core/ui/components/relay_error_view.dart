import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../brand/relay_illustration.dart';
import '../tokens/relay_layout.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_button.dart';

/// Error state of an async screen (`design/11` §3, UID-017, UID-041): the
/// `offline` illustration, an optional title, the message, and a tonal retry
/// button only when [onRetry] is given, so permanent failures get no futile
/// action. It is a live region.
class RelayErrorView extends StatelessWidget {
  const RelayErrorView({
    super.key,
    required this.message,
    this.title,
    this.onRetry,
    this.retryLabel,
  });

  final String message;
  final String? title;
  final VoidCallback? onRetry;
  final String? retryLabel;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final compact =
        MediaQuery.sizeOf(context).height < RelayLayout.compactHeight ||
        MediaQuery.textScalerOf(context).scale(1) > 1.5;
    final retry = onRetry;
    final label =
        retryLabel ??
        Localizations.of<AppLocalizations>(
          context,
          AppLocalizations,
        )?.actionRetry;
    return Semantics(
      container: true,
      liveRegion: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.xl,
          vertical: RelaySpacing.xl,
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            RelayIllustration(
              kind: RelayIllustrationKind.offline,
              size: compact
                  ? RelaySize.illustrationCompact
                  : RelaySize.illustration,
            ),
            const SizedBox(height: RelaySpacing.xl),
            if (title != null) ...[
              Text(
                title!,
                style: theme.textTheme.headlineSmall,
                textAlign: TextAlign.center,
              ),
              const SizedBox(height: RelaySpacing.sm),
            ],
            Text(
              message,
              textAlign: TextAlign.center,
              style: theme.textTheme.bodyLarge?.copyWith(
                color: title == null
                    ? scheme.onSurface
                    : scheme.onSurfaceVariant,
              ),
            ),
            if (retry != null && label != null) ...[
              const SizedBox(height: RelaySpacing.xl),
              RelayButton(
                label: label,
                variant: RelayButtonVariant.tonal,
                onPressed: retry,
              ),
            ],
          ],
        ),
      ),
    );
  }
}
