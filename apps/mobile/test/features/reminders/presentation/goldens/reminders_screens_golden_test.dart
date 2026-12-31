import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';

import '../../../../support/reminder_app.dart';
import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of the reminders (UID-040). The time comes from a
/// fixed clock, so "Today" is always the same day.
void main() => screenGoldens(remindersScenes);

final Map<String, ScreenScene> remindersScenes = {
  'reminders': _scene(_some, views: criticalViews),
  'reminders_empty': _scene(const [], views: criticalViews),
  'reminders_no_alerts': _scene(
    _some,
    permission: ReminderPermission.denied,
    views: criticalViews,
  ),
  'reminders_from_alert': _scene(_some, open: 'dentist'),
  'reminders_done_open': _scene(
    _some,
    act: (tester) => tapReminderText(tester, '1 done'),
  ),
  'reminders_later': _scene(
    _some,
    act: (tester) => tapReminderText(tester, 'Later'),
    views: criticalViews,
  ),
  'reminders_new': _scene(
    _some,
    act: (tester) => tapReminderText(tester, 'New reminder'),
    type: (tester) => tester.enterText(find.byType(EditableText), 'Buy milk'),
    views: criticalFieldViews,
  ),
};

final List<Reminder> _some = [
  reminder(
    'dentist',
    text: 'Call the dentist',
    dueAt: DateTime(2026, 12, 30, 9),
  ),
  reminder('milk', text: 'Buy milk', peer: 'sam'),
  reminder('plants', text: 'Water the plants', dueAt: DateTime(2027, 1, 1, 9)),
  reminder('old', text: 'Post the letter', doneAt: DateTime(2026, 12, 29, 8)),
];

ScreenScene _scene(
  List<Reminder> reminders, {
  ReminderPermission permission = ReminderPermission.granted,
  String? open,
  Future<void> Function(WidgetTester tester)? act,
  Future<void> Function(WidgetTester tester)? type,
  List<ScreenView> views = const [ScreenView.phone],
}) => ScreenScene(
  location: open == null ? '/reminders' : '/reminders?open=$open',
  arrange: act,
  type: type,
  views: views,
  overrides: () => reminderOverrides(
    FakeRemindersRepository(reminders),
    alerts: FakeReminderAlerts(current: permission),
  ),
);
