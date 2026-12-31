import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/reminder_alerts.dart';

/// Says that Relay can't alert, with the way to change it. It reads the answer
/// again when the person comes back from the settings.
class ReminderAlertsBanner extends ConsumerStatefulWidget {
  const ReminderAlertsBanner({super.key, required this.hasOpen});

  /// Before the first reminder nobody was asked, and there is nothing to say.
  final bool hasOpen;

  @override
  ConsumerState<ReminderAlertsBanner> createState() =>
      _ReminderAlertsBannerState();
}

class _ReminderAlertsBannerState extends ConsumerState<ReminderAlertsBanner> {
  late final AppLifecycleListener _lifecycle;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onResume: () => ref.invalidate(reminderPermissionProvider),
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  Future<void> _change({required bool ask}) async {
    if (_busy) return;
    setState(() => _busy = true);
    final alerts = ref.read(reminderAlertsProvider);
    try {
      ask ? await alerts.requestPermission() : await alerts.openSettings();
    } on Object {
      // The banner stays, so the person can try again.
    } finally {
      if (mounted) {
        setState(() => _busy = false);
        ref.invalidate(reminderPermissionProvider);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final permission = ref.watch(reminderPermissionProvider).value;
    final ask = permission == ReminderPermission.ask;
    if (permission == null ||
        permission == ReminderPermission.granted ||
        (ask && !widget.hasOpen)) {
      return const SizedBox.shrink();
    }
    final l10n = AppLocalizations.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: RelaySpacing.lg),
      child: RelayBanner(
        message: l10n.remindersAlertsOff,
        kind: RelayBannerKind.warning,
        actionLabel: ask
            ? l10n.remindersAlertsTurnOn
            : l10n.remindersAlertsSettings,
        actionEnabled: !_busy,
        onAction: () => unawaited(_change(ask: ask)),
      ),
    );
  }
}
