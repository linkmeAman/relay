import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';
import 'relay_avatar.dart';

/// Conversation or device row: avatar, title, subtitle and a trailing time
/// (UID-005). It is tappable only when [onTap] is given.
class RelayListTile extends StatelessWidget {
  const RelayListTile({
    super.key,
    required this.title,
    this.handle,
    this.subtitle,
    this.time,
    this.trailing,
    this.leadingIcon,
    this.badge,
    this.onTap,
  });

  final String title;
  final String? handle;
  final String? subtitle;
  final String? time;
  final Widget? trailing;

  /// Shown instead of an avatar, e.g. for a device list.
  final IconData? leadingIcon;
  final Widget? badge;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    final handle = this.handle;
    return ListTile(
      onTap: onTap,
      contentPadding: const EdgeInsets.symmetric(
        horizontal: RelaySpacing.lg,
        vertical: RelaySpacing.sm,
      ),
      leading: leadingIcon != null
          ? Icon(leadingIcon, size: RelaySpacing.xl)
          : handle != null
          ? RelayAvatar(handle: handle, size: RelaySpacing.xl + RelaySpacing.sm)
          : null,
      title: Row(
        children: [
          Flexible(child: Text(title, overflow: TextOverflow.ellipsis)),
          if (badge != null) ...[
            const SizedBox(width: RelaySpacing.sm),
            badge!,
          ],
        ],
      ),
      subtitle: subtitle == null
          ? null
          : Text(
              subtitle!,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: textTheme.bodyMedium?.copyWith(
                color: scheme.onSurfaceVariant,
              ),
            ),
      trailing:
          trailing ??
          (time == null
              ? null
              : Text(
                  time!,
                  style: textTheme.labelMedium?.copyWith(
                    color: scheme.onSurfaceVariant,
                  ),
                )),
    );
  }
}
