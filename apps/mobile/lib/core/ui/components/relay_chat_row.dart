import 'dart:math' as math;

import 'package:intl/intl.dart' show Bidi;
import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../tokens/relay_layout.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_avatar.dart';
import 'relay_badge.dart';
import 'relay_status_icon.dart';

/// What the preview line of a chat row shows.
enum RelayPreviewKind { none, self, peer, parked, failed, draft }

final RegExp _letter = RegExp(r'\p{L}', unicode: true);

/// The reading direction of [text] on its own, by its first letter; null leaves
/// it to the surroundings.
TextDirection? _directionOf(String text) {
  final letter = _letter.stringMatch(text);
  if (letter == null) return null;
  return Bidi.startsWithRtl(letter) ? TextDirection.rtl : TextDirection.ltr;
}

/// One chat in the chats list (`design/11` §5): a 56 dp avatar, the title and
/// a one-line preview, the time and an unread badge.
///
/// From 130% text, or when the time would take half of the room beside the
/// avatar, time and badge get their own line below the preview. The title and
/// the app's own words in the preview then wrap instead of being cut (UID-011).
///
/// Unread rows switch the title and preview to `onSurface` at weight 600 and
/// the time to `primary`, always together with the badge, so unread is never
/// color alone (UID-013). Screen readers hear one button node with
/// [semanticsLabel], built by the screen from ARB plurals.
class RelayChatRow extends StatelessWidget {
  const RelayChatRow({
    super.key,
    required this.handle,
    this.peerDeleted = false,
    required this.title,
    this.preview,
    this.previewKind = RelayPreviewKind.none,
    this.previewStatus,
    this.time,
    this.unreadCount = 0,
    required this.semanticsLabel,
    this.onTap,
    this.onLongPress,
  });

  final String handle;
  final bool peerDeleted;
  final String title;
  final String? preview;
  final RelayPreviewKind previewKind;

  /// Status of your own last message, for [RelayPreviewKind.self].
  final RelayMessageStatus? previewStatus;
  final String? time;
  final int unreadCount;
  final String semanticsLabel;
  final VoidCallback? onTap;
  final VoidCallback? onLongPress;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final l10n = AppLocalizations.of(context);
    final unread = unreadCount > 0;
    final emphasis = unread ? FontWeight.w600 : null;
    final previewStyle = theme.textTheme.bodyMedium?.copyWith(
      color: unread ? scheme.onSurface : scheme.onSurfaceVariant,
      fontWeight: emphasis,
    );
    final time = this.time;

    return Semantics(
      button: onTap != null,
      label: semanticsLabel,
      excludeSemantics: true,
      onTap: onTap,
      onLongPress: onLongPress,
      child: InkWell(
        onTap: onTap,
        onLongPress: onLongPress,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: RelaySize.chatRow),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.lg,
              vertical: RelaySpacing.md,
            ),
            child: LayoutBuilder(
              builder: (context, box) {
                final timeStyle = theme.textTheme.labelMedium?.copyWith(
                  color: unread ? scheme.primary : scheme.onSurfaceVariant,
                );
                final room =
                    box.maxWidth - RelayAvatarSize.xl - RelaySpacing.md;
                final stacked =
                    MediaQuery.textScalerOf(context).scale(1) >=
                        RelayLayout.stackTextScale ||
                    time != null &&
                        _widthOf(context, time, timeStyle) + RelaySpacing.sm >
                            room / 2;
                final timeText = time == null
                    ? null
                    : Text(time, style: timeStyle);
                final badge = unread
                    ? RelayBadge(
                        count: unreadCount,
                        semanticsLabel: RelayBadge.textOf(unreadCount),
                      )
                    : null;
                return Row(
                  children: [
                    RelayAvatar(
                      handle: peerDeleted ? null : handle,
                      size: RelayAvatarSize.xl,
                    ),
                    const SizedBox(width: RelaySpacing.md),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            title,
                            // A cut belongs at the end of the name.
                            textDirection: stacked ? null : _directionOf(title),
                            maxLines: stacked ? null : 1,
                            overflow: stacked ? null : TextOverflow.ellipsis,
                            style: theme.textTheme.titleMedium?.copyWith(
                              color: scheme.onSurface,
                            ),
                          ),
                          const SizedBox(height: RelaySpacing.xs),
                          _preview(context, l10n, previewStyle, wrap: stacked),
                          if (stacked &&
                              (timeText != null || badge != null)) ...[
                            const SizedBox(height: RelaySpacing.xs),
                            Row(
                              children: [
                                Expanded(
                                  child: timeText ?? const SizedBox.shrink(),
                                ),
                                if (badge != null) ...[
                                  const SizedBox(width: RelaySpacing.sm),
                                  badge,
                                ],
                              ],
                            ),
                          ],
                        ],
                      ),
                    ),
                    if (!stacked) ...[
                      const SizedBox(width: RelaySpacing.sm),
                      Column(
                        crossAxisAlignment: CrossAxisAlignment.end,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          ?timeText,
                          if (badge != null) ...[
                            const SizedBox(height: RelaySpacing.xs),
                            badge,
                          ],
                        ],
                      ),
                    ],
                  ],
                );
              },
            ),
          ),
        ),
      ),
    );
  }

  static double _widthOf(BuildContext context, String text, TextStyle? style) {
    final painter = TextPainter(
      text: TextSpan(text: text, style: style),
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
    )..layout();
    final width = painter.width;
    painter.dispose();
    return width;
  }

  Widget _preview(
    BuildContext context,
    AppLocalizations l10n,
    TextStyle? style, {
    required bool wrap,
  }) {
    final scheme = Theme.of(context).colorScheme;
    final preview = this.preview ?? '';
    Widget line(
      String text, {
      TextStyle? override,
      Widget? lead,
      TextDirection? direction,
      bool wrap = false,
    }) {
      final label = Text(
        text,
        textDirection: direction,
        maxLines: wrap ? null : 1,
        overflow: wrap ? null : TextOverflow.ellipsis,
        style: override ?? style,
      );
      if (lead == null) return label;
      return Row(
        children: [
          lead,
          const SizedBox(width: RelaySpacing.xs),
          Flexible(child: label),
        ],
      );
    }

    switch (previewKind) {
      case RelayPreviewKind.parked:
        return line(
          l10n.uiMessageRemoved,
          override: style?.copyWith(fontStyle: FontStyle.italic),
          wrap: wrap,
        );
      case RelayPreviewKind.failed:
        return line(
          l10n.uiNotSent,
          override: style?.copyWith(color: scheme.error),
          lead: Icon(
            Icons.error_rounded,
            size: RelaySize.iconStatus,
            color: scheme.error,
          ),
        );
      case RelayPreviewKind.self:
        final status = previewStatus;
        final showStatus =
            status == RelayMessageStatus.pending ||
            status == RelayMessageStatus.sent ||
            status == RelayMessageStatus.failed;
        return line(
          l10n.uiPreviewSelf(preview),
          lead: showStatus
              ? RelayStatusIcon(
                  status: status!,
                  semanticsLabel: '',
                  color: status == RelayMessageStatus.failed
                      ? scheme.error
                      : scheme.onSurfaceVariant,
                )
              : null,
        );
      case RelayPreviewKind.draft:
        // Two texts, so that only the second is cut and each has its own
        // reading direction. The word gives way only when it has no room alone.
        return LayoutBuilder(
          builder: (context, box) => line(
            preview,
            direction: _directionOf(preview),
            lead: ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: math.max(0, box.maxWidth - RelaySpacing.xs),
              ),
              child: Text(
                l10n.uiDraft,
                textDirection: _directionOf(l10n.uiDraft),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: style?.copyWith(
                  color: scheme.secondary,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ),
        );
      case RelayPreviewKind.peer:
        return line(preview);
      case RelayPreviewKind.none:
        return line(preview, wrap: wrap);
    }
  }
}
