import 'package:material_ui/material_ui.dart';

import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// Unread-count pill (`design/11` §3): at least 20×20 dp, `unreadBadge`
/// colors, tabular labelMedium. Shows `99+` above 99 and nothing at 0.
/// [semanticsLabel] is the localized count (an ARB plural, UID-016).
class RelayBadge extends StatelessWidget {
  const RelayBadge({
    super.key,
    required this.count,
    required this.semanticsLabel,
  });

  final int count;
  final String semanticsLabel;

  /// The visible text for [count].
  static String textOf(int count) => count > 99 ? '99+' : '$count';

  @override
  Widget build(BuildContext context) {
    if (count <= 0) return const SizedBox.shrink();
    final semantic = RelaySemanticColors.of(context);
    return Semantics(
      label: semanticsLabel,
      excludeSemantics: true,
      child: Container(
        constraints: const BoxConstraints(
          minHeight: RelaySize.badge,
          minWidth: RelaySize.badge,
        ),
        padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.sm),
        alignment: Alignment.center,
        decoration: ShapeDecoration(
          color: semantic.unreadBadge,
          shape: const StadiumBorder(),
        ),
        child: Text(
          textOf(count),
          textAlign: TextAlign.center,
          style: Theme.of(context).textTheme.labelMedium
              ?.copyWith(color: semantic.onUnreadBadge),
        ),
      ),
    );
  }
}
