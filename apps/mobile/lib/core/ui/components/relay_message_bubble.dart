import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';

enum RelayMessageStatus { pending, sent, delivered, read, failed }

/// One message in a timeline (UID-019, UID-020).
///
/// Status never relies on colour: pending is a clock, sent one check, delivered
/// two outlined checks, read two filled checks, and a failed message adds the
/// [retryLabel] text so it can be retried by tapping (UID-013).
class RelayMessageBubble extends StatelessWidget {
  const RelayMessageBubble({
    super.key,
    required this.time,
    required this.outgoing,
    required this.status,
    required this.statusLabel,
    required this.retryLabel,
    required this.removedLabel,
    this.text,
    this.senderLabel,
    this.parked = false,
    this.onRetry,
  });

  final String time;
  final bool outgoing;
  final RelayMessageStatus status;

  /// Localized description of [status] for screen readers (UID-009).
  final String statusLabel;
  final String retryLabel;
  final String removedLabel;

  /// Null for a parked message, which shows [removedLabel] instead.
  final String? text;

  /// Localized sender name read before the text by screen readers.
  final String? senderLabel;
  final bool parked;

  /// Only called for a failed, outgoing message (UID-020).
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final semantic = RelaySemanticColors.of(context);
    final background = outgoing
        ? semantic.bubbleOutgoing
        : semantic.bubbleIncoming;
    final foreground = outgoing
        ? semantic.onBubbleOutgoing
        : semantic.onBubbleIncoming;
    final failed = status == RelayMessageStatus.failed;
    final body = parked ? removedLabel : text ?? removedLabel;
    final textStyle = Theme.of(context).textTheme.bodyLarge
        ?.copyWith(color: foreground);
    final metaStyle = Theme.of(context).textTheme.labelSmall
        ?.copyWith(color: foreground);

    final meta = <Widget>[
      Text(time, style: metaStyle),
      if (outgoing && !parked) ...[
        const SizedBox(width: RelaySpacing.xs),
        _StatusIcon(status: status, color: foreground),
      ],
    ];

    final bubble = Container(
      constraints: const BoxConstraints(maxWidth: RelayLayout.maxBubbleWidth),
      padding: const EdgeInsets.symmetric(
        horizontal: RelaySpacing.md,
        vertical: RelaySpacing.sm,
      ),
      decoration: BoxDecoration(
        color: background,
        borderRadius: BorderRadius.circular(RelayRadius.bubble),
        border: failed ? Border.all(color: scheme.error, width: 2) : null,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (parked)
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.block, size: RelaySpacing.lg, color: foreground),
                const SizedBox(width: RelaySpacing.xs),
                Flexible(
                  child: Text(
                    body,
                    style: textStyle?.copyWith(fontStyle: FontStyle.italic),
                  ),
                ),
              ],
            )
          else
            Text(body, style: textStyle),
          const SizedBox(height: RelaySpacing.xs),
          Row(mainAxisSize: MainAxisSize.min, children: meta),
          if (failed) ...[
            const SizedBox(height: RelaySpacing.xs),
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(Icons.refresh, size: RelaySpacing.lg, color: scheme.error),
                const SizedBox(width: RelaySpacing.xs),
                Flexible(
                  child: Text(
                    retryLabel,
                    style: metaStyle?.copyWith(color: scheme.error),
                  ),
                ),
              ],
            ),
          ],
        ],
      ),
    );

    final label = [
      senderLabel,
      if (!parked) text,
      statusLabel,
      time,
    ].whereType<String>().join(', ');
    return Semantics(
      container: true,
      label: label,
      button: failed,
      onTap: failed ? onRetry : null,
      excludeSemantics: true,
      child: Align(
        alignment: outgoing ? Alignment.centerRight : Alignment.centerLeft,
        child: GestureDetector(onTap: failed ? onRetry : null, child: bubble),
      ),
    );
  }
}

class _StatusIcon extends StatelessWidget {
  const _StatusIcon({required this.status, required this.color});

  final RelayMessageStatus status;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final (icon, filled) = switch (status) {
      RelayMessageStatus.pending => (Icons.schedule, false),
      RelayMessageStatus.sent => (Icons.check, false),
      RelayMessageStatus.delivered => (Icons.done_all_outlined, false),
      RelayMessageStatus.read => (Icons.done_all, true),
      RelayMessageStatus.failed => (Icons.error_outline, false),
    };
    return Icon(
      icon,
      size: RelaySpacing.lg,
      color: color,
      semanticLabel: null,
      // The status is read by the bubble's semantics label; the icon is a
      // visual restatement of it, filled for `read` so shape, not colour,
      // distinguishes the states (UID-013).
      fill: filled ? 1 : 0,
    );
  }
}
