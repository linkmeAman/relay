import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_status_icon.dart';

/// A message that is shown as a card instead of a text bubble (ADR-075): the
/// card on the side of its sender, and time and status under it. The card has
/// its own buttons, so a screen reader reads its parts one by one, and then
/// who sent it, when, and its status.
class RelayMessageCard extends StatelessWidget {
  const RelayMessageCard({
    super.key,
    required this.child,
    required this.outgoing,
    required this.time,
    required this.status,
    required this.statusLabel,
    required this.failedLabel,
    this.senderLabel,
    this.onRetry,
    this.onLongPress,
    this.longPressHint,
  });

  final Widget child;
  final bool outgoing;
  final String time;
  final RelayMessageStatus status;
  final String statusLabel;

  /// The line under a card that was not sent.
  final String failedLabel;
  final String? senderLabel;

  /// Only called for a failed, outgoing message (UID-020).
  final VoidCallback? onRetry;
  final VoidCallback? onLongPress;
  final String? longPressHint;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final failed = outgoing && status == RelayMessageStatus.failed;
    final color = failed ? scheme.error : scheme.onSurfaceVariant;
    final style = theme.textTheme.labelSmall?.copyWith(color: color);
    final heading = [
      senderLabel,
      time,
      if (outgoing) statusLabel,
    ].whereType<String>().join(', ');
    final line = Semantics(
      label: heading,
      button: failed,
      onTap: failed ? onRetry : null,
      onLongPress: onLongPress,
      onLongPressHint: longPressHint,
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.only(
          top: RelaySpacing.xs,
          left: RelaySpacing.sm,
          right: RelaySpacing.sm,
        ),
        child: Wrap(
          alignment: WrapAlignment.end,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: RelaySpacing.xs,
          children: [
            if (failed) ...[
              Icon(
                Icons.error_rounded,
                size: RelaySize.iconStatus,
                color: color,
              ),
              Text(failedLabel, style: style),
            ],
            Text(time, style: style),
            if (outgoing && !failed)
              RelayStatusIcon(
                status: status,
                semanticsLabel: statusLabel,
                color: color,
              ),
          ],
        ),
      ),
    );
    return Align(
      alignment: outgoing
          ? AlignmentDirectional.centerEnd
          : AlignmentDirectional.centerStart,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: RelayLayout.maxBubbleWidth),
        child: FractionallySizedBox(
          widthFactor: RelayLayout.bubbleMaxFraction,
          child: GestureDetector(
            onTap: failed ? onRetry : null,
            onLongPress: onLongPress,
            // The line under the card says it for screen readers.
            excludeFromSemantics: true,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                child,
                Align(
                  alignment: outgoing
                      ? AlignmentDirectional.centerEnd
                      : AlignmentDirectional.centerStart,
                  child: line,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
