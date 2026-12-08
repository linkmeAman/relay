import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Banner shown while the engine is not online, but only once that has lasted
/// longer than [threshold] so fast reconnects never flash it (UID-018).
///
/// It takes the duration and the connection flag as values instead of reading a
/// stream, so widget tests can pump any moment.
class RelayConnectionBanner extends StatelessWidget {
  const RelayConnectionBanner({
    super.key,
    required this.connected,
    required this.offlineFor,
    required this.message,
    this.threshold = const Duration(seconds: 2),
  });

  final bool connected;
  final Duration offlineFor;
  final String message;
  final Duration threshold;

  bool get isVisible => !connected && offlineFor >= threshold;

  @override
  Widget build(BuildContext context) {
    if (!isVisible) return const SizedBox.shrink();
    final scheme = Theme.of(context).colorScheme;
    return Semantics(
      liveRegion: true,
      child: Container(
        width: double.infinity,
        color: scheme.secondaryContainer,
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: RelaySpacing.sm,
        ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Icon(
              Icons.sync,
              size: RelaySpacing.lg,
              color: scheme.onSecondaryContainer,
            ),
            const SizedBox(width: RelaySpacing.sm),
            Flexible(
              child: Text(
                message,
                style: Theme.of(context).textTheme.labelLarge
                    ?.copyWith(color: scheme.onSecondaryContainer),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
