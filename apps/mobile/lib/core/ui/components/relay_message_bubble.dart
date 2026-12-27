import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_status_icon.dart';

export 'relay_status_icon.dart' show RelayMessageStatus;

/// Where a bubble sits in a run of messages from the same sender.
enum RelayBubblePosition { single, first, middle, last }

/// One message in a timeline (`design/11` §5, UID-019, UID-020).
///
/// Messages use the theme's bubble roles; a failed one uses `bubbleFailed`,
/// an error border and a status line with an icon and [retryLabel], and
/// tapping it calls [onRetry]. The "baton" shape rounds every corner by 20
/// except the sender-side corners that face the next bubble of the group (8)
/// and the sender-side bottom corner of the last one (6). Time and status sit
/// at the bottom right, wrapping under the text at large scales. Status never
/// relies on color (UID-013): see [RelayStatusIcon]. Screen readers hear one
/// node: "You, 14:02, Sent. `text`" or "@asha, 14:03. `text`".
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
    this.position = RelayBubblePosition.single,
    this.onLongPress,
  });

  final String time;
  final bool outgoing;
  final RelayMessageStatus status;

  /// Localized description of [status] for screen readers (UID-009).
  final String statusLabel;

  /// The failed status line, e.g. "Not sent · Tap for options".
  final String retryLabel;
  final String removedLabel;

  /// Null for a parked message, which shows [removedLabel] instead.
  final String? text;

  /// Localized sender read first by screen readers ("You", "@asha").
  final String? senderLabel;
  final bool parked;

  /// Only called for a failed, outgoing message (UID-020).
  final VoidCallback? onRetry;
  final RelayBubblePosition position;
  final VoidCallback? onLongPress;

  /// The gap below a bubble at [position]: `xs` inside a group, `md` after
  /// its last bubble (UID-004).
  static double spacingAfter(RelayBubblePosition position) =>
      switch (position) {
        RelayBubblePosition.first ||
        RelayBubblePosition.middle => RelaySpacing.xs,
        _ => RelaySpacing.md,
      };

  /// The baton corners for [position] on the sender's side, which changes with
  /// the reading direction, as the bubble's place does.
  static BorderRadiusDirectional radiusFor(
    RelayBubblePosition position, {
    required bool outgoing,
  }) {
    const round = Radius.circular(RelayRadius.bubble);
    const joined = Radius.circular(RelayRadius.joined);
    const baton = Radius.circular(RelayRadius.baton);
    final (Radius top, Radius bottom) = switch (position) {
      RelayBubblePosition.single => (round, baton),
      RelayBubblePosition.first => (round, joined),
      RelayBubblePosition.middle => (round, joined),
      RelayBubblePosition.last => (round, baton),
    };
    return outgoing
        ? BorderRadiusDirectional.only(
            topStart: round,
            bottomStart: round,
            topEnd: top,
            bottomEnd: bottom,
          )
        : BorderRadiusDirectional.only(
            topEnd: round,
            bottomEnd: round,
            topStart: top,
            bottomStart: bottom,
          );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final semantic = RelaySemanticColors.of(context);
    final failed = outgoing && !parked && status == RelayMessageStatus.failed;
    final (Color background, Color foreground, Color meta) = parked
        ? (
            semantic.bubbleIncoming,
            scheme.onSurfaceVariant,
            scheme.onSurfaceVariant,
          )
        : failed
        ? (
            semantic.bubbleFailed,
            semantic.onBubbleFailed,
            semantic.onBubbleFailed,
          )
        : outgoing
        ? (
            semantic.bubbleOutgoing,
            semantic.onBubbleOutgoing,
            semantic.bubbleOutgoingMeta,
          )
        : (
            semantic.bubbleIncoming,
            semantic.onBubbleIncoming,
            semantic.bubbleIncomingMeta,
          );
    final body = parked ? removedLabel : text ?? removedLabel;
    final textStyle = theme.textTheme.bodyLarge?.copyWith(color: foreground);
    final metaStyle = theme.textTheme.labelSmall?.copyWith(color: meta);

    final Widget content = parked
        ? Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                Icons.block_rounded,
                size: RelaySize.iconStatus,
                color: foreground,
              ),
              const SizedBox(width: RelaySpacing.xs),
              Flexible(
                child: Text(
                  body,
                  style: textStyle?.copyWith(fontStyle: FontStyle.italic),
                ),
              ),
            ],
          )
        : Text(body, style: textStyle);
    final metaRow = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(time, style: metaStyle),
        if (outgoing && !parked && !failed) ...[
          const SizedBox(width: RelaySpacing.xs),
          RelayStatusIcon(
            status: status,
            semanticsLabel: statusLabel,
            color: meta,
          ),
        ],
      ],
    );

    final bubble = Container(
      padding: const EdgeInsets.symmetric(
        horizontal: RelaySpacing.md,
        vertical: RelaySpacing.sm,
      ),
      decoration: BoxDecoration(
        color: background,
        border: failed ? Border.all(color: scheme.error) : null,
        borderRadius: radiusFor(position, outgoing: outgoing),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        mainAxisSize: MainAxisSize.min,
        children: [
          Wrap(
            alignment: WrapAlignment.end,
            crossAxisAlignment: WrapCrossAlignment.end,
            spacing: RelaySpacing.sm,
            runSpacing: RelaySpacing.xs,
            children: [content, metaRow],
          ),
          if (failed) ...[
            const SizedBox(height: RelaySpacing.xs),
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  Icons.error_rounded,
                  size: RelaySize.iconStatus,
                  color: foreground,
                ),
                const SizedBox(width: RelaySpacing.xs),
                Flexible(
                  child: Text(
                    retryLabel,
                    style: metaStyle?.copyWith(color: foreground),
                  ),
                ),
              ],
            ),
          ],
        ],
      ),
    );

    final heading = [
      senderLabel,
      time,
      if (outgoing && !parked) statusLabel,
    ].whereType<String>().join(', ');
    final label = heading.isEmpty ? body : '$heading. $body';
    return Semantics(
      container: true,
      label: label,
      button: failed,
      onTap: failed ? onRetry : null,
      onLongPress: onLongPress,
      excludeSemantics: true,
      child: Align(
        alignment: outgoing
            ? AlignmentDirectional.centerEnd
            : AlignmentDirectional.centerStart,
        child: LayoutBuilder(
          builder: (context, constraints) {
            final fraction = constraints.maxWidth.isFinite
                ? constraints.maxWidth * RelayLayout.bubbleMaxFraction
                : RelayLayout.maxBubbleWidth;
            final maxWidth = fraction < RelayLayout.maxBubbleWidth
                ? fraction
                : RelayLayout.maxBubbleWidth;
            return ConstrainedBox(
              constraints: BoxConstraints(maxWidth: maxWidth),
              child: GestureDetector(
                onTap: failed ? onRetry : null,
                onLongPress: onLongPress,
                child: bubble,
              ),
            );
          },
        ),
      ),
    );
  }
}
