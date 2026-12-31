import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/presentation/widgets/reminders_tile.dart';

import '../../../support/reminder_app.dart';

void main() {
  Future<int Function()> pump(
    WidgetTester tester,
    FakeRemindersRepository repository,
  ) async {
    var taps = 0;
    await ReminderApp(
      repository,
      home: Scaffold(
        body: Center(
          child: SizedBox(
            width: 160,
            child: RemindersTile(onTap: () => taps++),
          ),
        ),
      ),
    ).pump(tester);
    return () => taps;
  }

  for (final (name, List<Reminder> reminders, line) in [
    ('nothing', const <Reminder>[], 'Nothing planned'),
    (
      'only done ones',
      [reminder('a', doneAt: reminderToday)],
      'Nothing planned',
    ),
    (
      'one later today',
      [
        reminder('b', dueAt: DateTime(2027, 1, 5)),
        reminder('a', text: 'Buy milk'),
      ],
      'Buy milk · around 18:00',
    ),
    (
      'one on another day',
      [reminder('a', text: 'Buy milk', dueAt: DateTime(2027, 1, 1, 9))],
      'Buy milk · Tomorrow, around 09:00',
    ),
    (
      'a long text, so that the time stays in sight',
      [reminder('a', text: 'Ask the landlord about the broken window')],
      'Ask the landlord about the… · around 18:00',
    ),
    ('one that is due', [reminder('a', dueAt: reminderToday)], '1 is due'),
    (
      'two that are due',
      [
        reminder('a', dueAt: reminderToday),
        reminder('b', dueAt: DateTime(2026, 12, 1)),
        reminder('c'),
      ],
      '2 are due',
    ),
  ]) {
    testWidgets('shows $name', (tester) async {
      final semantics = tester.ensureSemantics();
      await pump(tester, FakeRemindersRepository(reminders));
      expect(find.text(line), findsOneWidget);
      expect(tester.getSemantics(find.text(line)).label, 'Reminders\n$line');
      semantics.dispose();
    });
  }

  testWidgets('opens the page, also when the list can\'t be read', (
    tester,
  ) async {
    final taps = await pump(
      tester,
      FakeRemindersRepository()
        ..watchError = const RelayFailure(RelayErrorCode.storage),
    );
    expect(find.text('Open to try again'), findsOneWidget);
    await tester.tap(find.byType(RemindersTile));
    expect(taps(), 1);
  });

  testWidgets('says what is due at once when the phone wakes up', (
    tester,
  ) async {
    final app = ReminderApp(
      FakeRemindersRepository([reminder('a', text: 'Buy milk')]),
      home: Scaffold(body: RemindersTile(onTap: () {})),
    );
    await app.pump(tester);
    expect(find.text('Buy milk · around 18:00'), findsOneWidget);
    await wakeReminders(tester, app, DateTime(2026, 12, 31, 18, 5));
    expect(find.text('1 is due'), findsOneWidget);
  });
}
