import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/reminder_models.dart';

enum ReminderOption { changeTime, openChat, delete }

/// What can be done with one reminder of the list. The page does it.
class ReminderOptionsSheet extends StatelessWidget {
  const ReminderOptionsSheet({super.key, required this.reminder});

  final Reminder reminder;

  static Future<ReminderOption?> show(
    BuildContext context,
    Reminder reminder,
  ) => RelaySheet.show<ReminderOption>(
    context,
    title: AppLocalizations.of(context).remindersOptionsTitle,
    child: ReminderOptionsSheet(reminder: reminder),
  );

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    void choose(ReminderOption option) => Navigator.of(context).pop(option);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(reminder.text, style: Theme.of(context).textTheme.bodyLarge),
        const SizedBox(height: RelaySpacing.lg),
        RelaySection(
          children: [
            if (!reminder.isDone)
              RelaySettingsRow(
                icon: Icons.schedule_rounded,
                title: l10n.remindersActionChangeTime,
                onTap: () => choose(ReminderOption.changeTime),
              ),
            if (reminder.conversationId != null)
              RelaySettingsRow(
                icon: Icons.chat_bubble_outline_rounded,
                title: l10n.remindersActionOpenChat,
                onTap: () => choose(ReminderOption.openChat),
              ),
            RelaySettingsRow(
              icon: Icons.delete_outline_rounded,
              title: l10n.remindersActionDelete,
              destructive: true,
              onTap: () => choose(ReminderOption.delete),
            ),
          ],
        ),
      ],
    );
  }
}
