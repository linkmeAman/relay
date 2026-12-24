import 'package:material_ui/material_ui.dart';

import 'relay_button.dart';

/// Confirmation dialog of `design/11` §4: radius `lg`, headlineSmall title,
/// right-aligned text actions. A [destructive] confirm is drawn in `error`
/// and its label names the action ("Sign out", "Remove device").
abstract final class RelayDialog {
  /// Resolves to true only when the user confirms; dismissing is false.
  static Future<bool> confirm(
    BuildContext context, {
    required String title,
    required String body,
    required String confirmLabel,
    required String cancelLabel,
    bool destructive = false,
  }) async {
    final result = await showDialog<bool>(
      context: context,
      builder: (context) {
        final scheme = Theme.of(context).colorScheme;
        final confirm = RelayButton(
          label: confirmLabel,
          variant: RelayButtonVariant.text,
          onPressed: () => Navigator.of(context).pop(true),
        );
        return AlertDialog(
          scrollable: true,
          title: Text(title),
          content: Text(body),
          actions: [
            RelayButton(
              label: cancelLabel,
              variant: RelayButtonVariant.text,
              onPressed: () => Navigator.of(context).pop(false),
            ),
            if (destructive)
              TextButtonTheme(
                data: TextButtonThemeData(
                  style: TextButton.styleFrom(foregroundColor: scheme.error)
                      .merge(TextButtonTheme.of(context).style),
                ),
                child: confirm,
              )
            else
              confirm,
          ],
        );
      },
    );
    return result ?? false;
  }
}
