import 'dart:convert';

import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_typography.dart';

/// Avatar built from a handle (`design/11` §5): 1–2 initials in Sora 600 on a
/// circle from the `avatarPalette`, picked by a stable FNV-1a hash of the
/// lowercase handle. It never shows a profile image yet. Screen readers hear
/// "@handle".
class RelayAvatar extends StatelessWidget {
  const RelayAvatar({
    super.key,
    required this.handle,
    this.size = RelayAvatarSize.lg,
  });

  final String? handle;

  /// One of the [RelayAvatarSize] tokens.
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

  /// The handle without a leading `@`, lowercased: what the hash reads.
  static String normalize(String handle) =>
      handle.replaceFirst(RegExp('^@'), '').toLowerCase();

  /// 32-bit FNV-1a over the UTF-8 bytes of [input].
  static int fnv1a32(String input) {
    var hash = 0x811c9dc5;
    for (final byte in utf8.encode(input)) {
      hash ^= byte;
      hash = (hash * 0x01000193) & 0xffffffff;
    }
    return hash;
  }

  /// The palette entry of [handle]: FNV-1a(normalized handle) mod [length].
  static int paletteIndexOf(String handle, {int length = 6}) =>
      fnv1a32(normalize(handle)) % length;

  @override
  Widget build(BuildContext context) {
    final handle = this.handle;
    if (handle == null) {
      final scheme = Theme.of(context).colorScheme;
      return Container(
        width: size,
        height: size,
        decoration: BoxDecoration(
          color: scheme.surfaceContainerHighest,
          shape: BoxShape.circle,
        ),
        child: Icon(
          Icons.person_rounded,
          size: size * 0.6,
          color: scheme.onSurfaceVariant,
        ),
      );
    }
    final palette = RelaySemanticColors.of(context).avatarPalette;
    final (background, foreground) =
        palette[paletteIndexOf(handle, length: palette.length)];
    return Semantics(
      label: _labelOf(context, handle),
      excludeSemantics: true,
      child: Container(
        width: size,
        height: size,
        alignment: Alignment.center,
        decoration: BoxDecoration(color: background, shape: BoxShape.circle),
        child: Text(
          initialsOf(handle),
          textScaler: TextScaler.noScaling,
          style: TextStyle(
            fontFamily: RelayTypography.display,
            fontWeight: FontWeight.w600,
            fontSize: size * 0.4,
            height: 1,
            color: foreground,
          ),
        ),
      ),
    );
  }

  /// "@handle" from the ARB; a bare tree without app localizations (a
  /// component preview) still reads the handle with its `@`.
  String _labelOf(BuildContext context, String handle) {
    final bare = normalizeForLabel(handle);
    final l10n = Localizations.of<AppLocalizations>(context, AppLocalizations);
    return l10n?.a11yAvatarOf(bare) ?? '@$bare';
  }

  /// The handle as the label shows it, without a leading `@` (the ARB string
  /// adds it).
  static String normalizeForLabel(String handle) =>
      handle.replaceFirst(RegExp('^@'), '');
}
