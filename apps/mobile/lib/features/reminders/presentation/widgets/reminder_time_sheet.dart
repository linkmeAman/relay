import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/reminders_providers.dart';
import '../../domain/reminder_times.dart';
import 'reminder_time_picker.dart';
import 'reminder_words.dart';

/// Another time for a reminder that is there already: one tap on a quick time,
/// or a picked one. Each row says when that is.
class ReminderTimeSheet extends ConsumerStatefulWidget {
  const ReminderTimeSheet({super.key, this.current});

  /// The time it has now, where the calendar starts.
  final DateTime? current;

  /// The chosen time, or null when the sheet was closed.
  static Future<DateTime?> show(
    BuildContext context, {
    required String title,
    DateTime? current,
  }) => RelaySheet.show<DateTime>(
    context,
    title: title,
    child: ReminderTimeSheet(current: current),
  );

  @override
  ConsumerState<ReminderTimeSheet> createState() => _ReminderTimeSheetState();
}

class _ReminderTimeSheetState extends ConsumerState<ReminderTimeSheet> {
  bool _past = false;

  Future<void> _pick() async {
    final clock = ref.read(reminderClockProvider);
    final at = await pickReminderTime(
      context,
      now: clock(),
      initial: widget.current,
    );
    if (at == null || !mounted) return;
    if (at.isAfter(clock())) {
      Navigator.of(context).pop(at);
    } else {
      setState(() => _past = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final now = ref.watch(reminderNowProvider);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (_past) ...[
          RelayBanner(
            message: l10n.remindersErrorTimePast,
            kind: RelayBannerKind.error,
          ),
          const SizedBox(height: RelaySpacing.lg),
        ],
        RelaySection(
          children: [
            for (final option in reminderQuickTimes(now))
              RelaySettingsRow(
                icon: switch (option.kind) {
                  ReminderQuickTime.inOneHour => Icons.schedule_rounded,
                  ReminderQuickTime.thisEvening ||
                  ReminderQuickTime.tonight => Icons.nights_stay_outlined,
                  ReminderQuickTime.tomorrowMorning => Icons.wb_sunny_outlined,
                },
                title: reminderQuickLabel(context, option),
                subtitle: reminderWhen(context, option.at, now),
                onTap: () => Navigator.of(context).pop(
                  reminderQuickTimeAt(
                    option,
                    ref.read(reminderClockProvider)(),
                  ),
                ),
              ),
            RelaySettingsRow(
              icon: Icons.calendar_month_rounded,
              title: l10n.remindersPickTime,
              chevron: true,
              onTap: _pick,
            ),
          ],
        ),
      ],
    );
  }
}
