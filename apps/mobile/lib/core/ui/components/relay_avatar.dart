import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Avatar built from a handle: initials plus a stable colour per handle
/// (UID-005). It never shows a profile image yet.
class RelayAvatar extends StatelessWidget {
  const RelayAvatar({
    super.key,
    required this.handle,
    this.size = RelaySpacing.touchTarget,
  });

  final String handle;
  final double size;

  /// `alice` and `@alice_wonder` become `AL` and `AW`.
  static String initialsOf(String handle) {
    final cleaned = handle.replaceFirst(RegExp('^@'), '');
    final parts = cleaned
        .split(RegExp('[^A-Za-z0-9]+'))
        .where((part) => part.isNotEmpty)
        .toList();
    if (parts.isEmpty) return '?';
    if (parts.length == 1) {
      final word = parts.single;
      return word.substring(0, word.length >= 2 ? 2 : 1).toUpperCase();
    }
    return '${parts.first[0]}${parts[1][0]}'.toUpperCase();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final palette = [
      (scheme.primaryContainer, scheme.onPrimaryContainer),
      (scheme.secondaryContainer, scheme.onSecondaryContainer),
      (scheme.tertiaryContainer, scheme.onTertiaryContainer),
      (scheme.surfaceContainerHighest, scheme.onSurface),
    ];
    final hash = handle.codeUnits.fold<int>(0, (sum, unit) => sum + unit);
    final (background, foreground) = palette[hash % palette.length];
    final initials = initialsOf(handle);
    return Semantics(
      label: handle,
      excludeSemantics: true,
      child: Container(
        width: size,
        height: size,
        alignment: Alignment.center,
        decoration: BoxDecoration(color: background, shape: BoxShape.circle),
        child: Text(
          initials,
          style: Theme.of(context).textTheme.labelLarge
              ?.copyWith(color: foreground),
        ),
      ),
    );
  }
}
