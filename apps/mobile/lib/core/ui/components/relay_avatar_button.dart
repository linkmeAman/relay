import 'package:material_ui/material_ui.dart';

import '../tokens/relay_size.dart';
import 'relay_avatar.dart';

/// A 40 dp [RelayAvatar] in a 48 dp target (`design/11` §1), e.g. the "You"
/// button in the chats app bar. While [handle] is null (still loading) it
/// shows a neutral person glyph. [tooltip] is also the semantics label.
class RelayAvatarButton extends StatelessWidget {
  const RelayAvatarButton({
    super.key,
    required this.handle,
    required this.tooltip,
    required this.onPressed,
  });

  final String? handle;
  final String tooltip;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final handle = this.handle;
    final Widget avatar = handle == null
        ? Container(
            width: RelayAvatarSize.md,
            height: RelayAvatarSize.md,
            decoration: BoxDecoration(
              color: scheme.surfaceContainerHighest,
              shape: BoxShape.circle,
            ),
            child: Icon(
              Icons.person_rounded,
              size: RelaySize.icon,
              color: scheme.onSurfaceVariant,
            ),
          )
        : RelayAvatar(handle: handle, size: RelayAvatarSize.md);
    return Tooltip(
      message: tooltip,
      excludeFromSemantics: true,
      child: Semantics(
        button: true,
        label: tooltip,
        excludeSemantics: true,
        onTap: onPressed,
        child: InkResponse(
          onTap: onPressed,
          radius: RelaySize.touch / 2,
          child: SizedBox.square(
            dimension: RelaySize.touch,
            child: Center(child: avatar),
          ),
        ),
      ),
    );
  }
}
