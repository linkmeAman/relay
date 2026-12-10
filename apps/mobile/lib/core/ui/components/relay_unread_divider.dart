import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// "New messages" marker above the first unread message (`design/11` §5): a
/// 1 dp `primary` line with a `primaryContainer` label chip in the middle.
class RelayUnreadDivider extends StatelessWidget {
  const RelayUnreadDivider({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.md),
      child: SizedBox(
        width: double.infinity,
        child: Stack(
          alignment: Alignment.center,
          children: [
            Positioned.fill(
              child: Center(
                child: Divider(height: 1, thickness: 1, color: scheme.primary),
              ),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.xxl),
              child: Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.md,
                  vertical: RelaySpacing.xs,
                ),
                decoration: ShapeDecoration(
                  color: scheme.primaryContainer,
                  shape: const StadiumBorder(),
                ),
                child: Text(
                  label,
                  textAlign: TextAlign.center,
                  style: theme.textTheme.labelSmall?.copyWith(
                    color: scheme.onPrimaryContainer,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
