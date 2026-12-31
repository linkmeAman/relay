import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../application/reminder_alerts.dart';
import '../../application/reminders_providers.dart';

/// Whether [id], just added, is the first reminder: the list holds no other. A
/// list that isn't there yet or can't be read counts as empty, because then only
/// the permission can tell whether the person was asked. Ask it after the
/// change, while [remindersProvider] is watched.
bool isFirstReminder(WidgetRef ref, String id) =>
    !(ref.read(remindersProvider).value?.any((each) => each.id != id) ?? false);

/// Asks whether Relay may alert, right after the first reminder was set: one
/// sentence of Relay first, then the question of the system. It does nothing
/// when the person was asked before or the phone can't tell. The list has a
/// banner for a no.
Future<void> askForReminderAlerts(BuildContext context) async {
  final container = ProviderScope.containerOf(context, listen: false);
  try {
    final alerts = container.read(reminderAlertsProvider);
    if (await alerts.permission() != ReminderPermission.ask) return;
    if (!context.mounted) return;
    final l10n = AppLocalizations.of(context);
    final go = await RelayDialog.confirm(
      context,
      title: l10n.remindersAlertsTitle,
      body: l10n.remindersAlertsBody,
      confirmLabel: l10n.remindersAlertsContinue,
      cancelLabel: l10n.remindersAlertsNotNow,
    );
    if (go) await alerts.requestPermission();
  } on Object {
    // The reminder is set either way.
  } finally {
    if (context.mounted) container.invalidate(reminderPermissionProvider);
  }
}
