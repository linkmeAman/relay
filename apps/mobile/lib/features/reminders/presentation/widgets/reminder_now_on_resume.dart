import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../application/reminders_providers.dart';

/// Reads the time again when the person comes back to Relay: the timer of
/// [reminderNowProvider] stands still while the phone sleeps. It goes around
/// whatever shows that time.
class ReminderNowOnResume extends ConsumerStatefulWidget {
  const ReminderNowOnResume({super.key, required this.child});

  final Widget child;

  @override
  ConsumerState<ReminderNowOnResume> createState() =>
      _ReminderNowOnResumeState();
}

class _ReminderNowOnResumeState extends ConsumerState<ReminderNowOnResume> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(
      onResume: () => ref.invalidate(reminderNowProvider),
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
