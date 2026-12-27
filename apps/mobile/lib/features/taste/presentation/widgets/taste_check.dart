import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// A box to tick, with its whole text as the target. The [error] has its own
/// words, so it is never colour alone (UID-013).
class TasteCheck extends StatelessWidget {
  const TasteCheck({
    super.key,
    required this.label,
    required this.value,
    required this.onChanged,
    this.help,
    this.error,
  });

  final String label;
  final String? help;
  final bool value;
  final ValueChanged<bool> onChanged;
  final String? error;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final error = this.error;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Material(
          color: scheme.surfaceContainerLow,
          clipBehavior: Clip.antiAlias,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(RelayRadius.md),
            side: BorderSide(
              color: error != null
                  ? scheme.error
                  : value
                  ? scheme.primary
                  : scheme.outline,
              width: value ? 2 : 1,
            ),
          ),
          child: CheckboxListTile(
            value: value,
            onChanged: (value) => onChanged(value ?? false),
            isError: error != null,
            controlAffinity: ListTileControlAffinity.leading,
            contentPadding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.sm,
              vertical: RelaySpacing.xs,
            ),
            title: Text(label),
            subtitle: help == null ? null : Text(help!),
          ),
        ),
        if (error != null)
          Padding(
            padding: const EdgeInsets.only(top: RelaySpacing.xs),
            child: Semantics(
              liveRegion: true,
              child: Text(
                error,
                style: theme.textTheme.bodySmall?.copyWith(color: scheme.error),
              ),
            ),
          ),
      ],
    );
  }
}
