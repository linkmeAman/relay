import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_choice.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/reminder_times.dart';
import 'reminder_words.dart';

/// The quick times and Pick a time, two in a row, or below each other with
/// large text.
class ReminderTimeGrid extends StatelessWidget {
  const ReminderTimeGrid({
    super.key,
    required this.options,
    required this.selected,
    required this.picked,
    required this.onQuick,
    required this.onPick,
  });

  final List<ReminderQuickOption> options;
  final ReminderQuickTime? selected;

  /// Whether the time came from the calendar.
  final bool picked;
  final ValueChanged<ReminderQuickOption>? onQuick;
  final VoidCallback? onPick;

  @override
  Widget build(BuildContext context) {
    final onQuick = this.onQuick;
    final chips = [
      for (final option in options)
        RelayChoiceChip(
          label: reminderQuickLabel(context, option),
          selected: option.kind == selected,
          expand: true,
          onTap: onQuick == null ? null : () => onQuick(option),
        ),
      RelayChoiceChip(
        label: AppLocalizations.of(context).remindersPickTime,
        selected: picked,
        expand: true,
        onTap: onPick,
      ),
    ];
    final columns =
        MediaQuery.textScalerOf(context).scale(1) >= RelayLayout.stackTextScale
        ? 1
        : 2;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        for (var row = 0; row < chips.length; row += columns) ...[
          if (row > 0) const SizedBox(height: RelaySpacing.sm),
          // Both of a row are as tall as the one whose label wraps.
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (var i = row; i < row + columns; i++) ...[
                  if (i > row) const SizedBox(width: RelaySpacing.sm),
                  Expanded(
                    child: i < chips.length ? chips[i] : const SizedBox(),
                  ),
                ],
              ],
            ),
          ),
        ],
      ],
    );
  }
}
