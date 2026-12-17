import 'package:material_ui/material_ui.dart';

import '../motion/relay_motion.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// What the engine connection is doing, as far as the banner cares.
/// [serverUpdateNeeded] is a resync that waits for a server update, which the
/// user can act on, so it never reads as a transient "Updating…" (ADR-029).
enum RelayConnectionPhase {
  live,
  connecting,
  updating,
  offline,
  serverUpdateNeeded,
}

/// Slim strip under the app bar while the engine is not live, shown only once
/// that has lasted at least [threshold] so fast reconnects never flash it
/// (`design/11` §3, UID-018). It is a polite live region, and pairs an icon
/// with the label (UID-013). It slides in over `short`, instantly under
/// reduced motion.
///
/// It takes the phase and duration as values instead of reading a stream, so
/// widget tests can pump any moment.
class RelayConnectionBanner extends StatelessWidget {
  /// The v2 API: [phase], [notLiveFor] and one label per phase. The G2
  /// parameters `connected`, `offlineFor` and `message` still work until
  /// P3–P5 move every screen over.
  const RelayConnectionBanner({
    super.key,
    RelayConnectionPhase? phase,
    Duration? notLiveFor,
    String? connectingLabel,
    this.updatingLabel,
    this.offlineLabel,
    this.serverUpdateLabel,
    @Deprecated('v2: use phase') bool? connected,
    @Deprecated('v2: use notLiveFor') Duration? offlineFor,
    @Deprecated('v2: use connectingLabel') String? message,
    this.threshold = const Duration(seconds: 2),
  }) : assert(
         phase != null || connected != null,
         'RelayConnectionBanner needs a phase',
       ),
       assert(
         connectingLabel != null || message != null,
         'RelayConnectionBanner needs a connecting label',
       ),
       _phase = phase,
       _connected = connected,
       _notLiveFor = notLiveFor ?? offlineFor ?? Duration.zero,
       _connectingLabel = connectingLabel ?? message ?? '';

  final RelayConnectionPhase? _phase;
  final bool? _connected;
  final Duration _notLiveFor;
  final String _connectingLabel;
  final String? updatingLabel;
  final String? offlineLabel;

  /// The label of [RelayConnectionPhase.serverUpdateNeeded].
  final String? serverUpdateLabel;
  final Duration threshold;

  RelayConnectionPhase get phase =>
      _phase ??
      (_connected ?? false
          ? RelayConnectionPhase.live
          : RelayConnectionPhase.connecting);

  Duration get notLiveFor => _notLiveFor;

  bool get isVisible =>
      phase != RelayConnectionPhase.live && notLiveFor >= threshold;

  String get label => switch (phase) {
    RelayConnectionPhase.updating => updatingLabel ?? _connectingLabel,
    RelayConnectionPhase.offline => offlineLabel ?? _connectingLabel,
    RelayConnectionPhase.serverUpdateNeeded =>
      serverUpdateLabel ?? _connectingLabel,
    _ => _connectingLabel,
  };

  @override
  Widget build(BuildContext context) {
    final strip = isVisible ? _strip(context) : const SizedBox.shrink();
    final duration = RelayMotion.of(context, RelayMotion.short);
    // A zero-length AnimatedSize re-dirties itself during layout, so reduced
    // motion shows the strip without one (UID-012).
    if (duration == Duration.zero) return strip;
    return ClipRect(
      child: AnimatedSize(
        duration: duration,
        curve: RelayMotion.enter,
        alignment: Alignment.topCenter,
        child: strip,
      ),
    );
  }

  Widget _strip(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final icon = switch (phase) {
      RelayConnectionPhase.offline => Icons.cloud_off_rounded,
      RelayConnectionPhase.serverUpdateNeeded => Icons.dns_rounded,
      _ => Icons.sync_rounded,
    };
    return Semantics(
      liveRegion: true,
      container: true,
      child: Container(
        width: double.infinity,
        constraints: const BoxConstraints(
          minHeight: RelaySize.connectionBanner,
        ),
        color: scheme.secondaryContainer,
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: RelaySpacing.xs,
        ),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Icon(
              icon,
              size: RelaySize.iconStatus,
              color: scheme.onSecondaryContainer,
            ),
            const SizedBox(width: RelaySpacing.sm),
            Flexible(
              child: Text(
                label,
                style: theme.textTheme.labelMedium?.copyWith(
                  color: scheme.onSecondaryContainer,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
