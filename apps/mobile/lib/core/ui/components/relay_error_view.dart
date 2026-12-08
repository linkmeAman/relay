import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Error state of an async screen (UID-017, UID-041). Retry is offered only
/// when [onRetry] is given, so permanent failures get no futile action.
class RelayErrorView extends StatelessWidget {
  const RelayErrorView({
    super.key,
    required this.message,
    this.onRetry,
    this.retryLabel,
  });

  final String message;
  final VoidCallback? onRetry;
  final String? retryLabel;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Semantics(
      container: true,
      liveRegion: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: RelaySpacing.xl),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              Icons.error_outline,
              size: RelaySpacing.xxl,
              color: scheme.error,
            ),
            const SizedBox(height: RelaySpacing.md),
            Text(message, textAlign: TextAlign.center),
            if (onRetry != null && retryLabel != null) ...[
              const SizedBox(height: RelaySpacing.lg),
              FilledButton(onPressed: onRetry, child: Text(retryLabel!)),
            ],
          ],
        ),
      ),
    );
  }
}
