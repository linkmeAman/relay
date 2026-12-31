import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_message_bubble.dart';
import '../../../../core/ui/components/relay_status_icon.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// A confirmed text bubble with its saved mark beside the time.
class SavedMessageBubble extends StatelessWidget {
  const SavedMessageBubble({
    super.key,
    required this.text,
    required this.time,
    required this.outgoing,
    required this.position,
    required this.status,
    required this.statusLabel,
    required this.savedLabel,
    this.senderLabel,
    this.onLongPress,
  });

  final String? text;
  final String time;
  final bool outgoing;
  final RelayBubblePosition position;
  final RelayMessageStatus status;
  final String statusLabel;
  final String savedLabel;
  final String? senderLabel;
  final VoidCallback? onLongPress;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final semantic = RelaySemanticColors.of(context);
    final background = outgoing
        ? semantic.bubbleOutgoing
        : semantic.bubbleIncoming;
    final foreground = outgoing
        ? semantic.onBubbleOutgoing
        : semantic.onBubbleIncoming;
    final meta = outgoing
        ? semantic.bubbleOutgoingMeta
        : semantic.bubbleIncomingMeta;
    final body = text ?? '';
    final heading = [
      senderLabel,
      time,
      savedLabel,
      if (outgoing) statusLabel,
    ].whereType<String>().join(', ');
    return Semantics(
      container: true,
      label: '$heading. $body',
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
                onLongPress: onLongPress,
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: RelaySpacing.md,
                    vertical: RelaySpacing.sm,
                  ),
                  decoration: BoxDecoration(
                    color: background,
                    borderRadius: RelayMessageBubble.radiusFor(
                      position,
                      outgoing: outgoing,
                    ),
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
                        children: [
                          Text(
                            body,
                            style: theme.textTheme.bodyLarge?.copyWith(
                              color: foreground,
                            ),
                          ),
                          Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Text(
                                time,
                                style: theme.textTheme.labelSmall?.copyWith(
                                  color: meta,
                                ),
                              ),
                              const SizedBox(width: RelaySpacing.xs),
                              Icon(
                                Icons.bookmark_rounded,
                                size: RelaySize.iconStatus,
                                color: meta,
                              ),
                              if (outgoing) ...[
                                const SizedBox(width: RelaySpacing.xs),
                                RelayStatusIcon(
                                  status: status,
                                  semanticsLabel: statusLabel,
                                  color: meta,
                                ),
                              ],
                            ],
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
            );
          },
        ),
      ),
    );
  }
}
