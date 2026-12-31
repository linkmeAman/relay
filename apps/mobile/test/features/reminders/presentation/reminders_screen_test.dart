import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_empty_view.dart';
import 'package:relay/core/ui/components/relay_loading_view.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/presentation/widgets/reminder_list_card.dart';

import '../../../support/reminder_app.dart';

class _SlowReminderAlerts extends FakeReminderAlerts {
  _SlowReminderAlerts({super.current});

  Completer<void>? requestGate;
  Completer<void>? settingsGate;
  Object? requestError;
  Object? settingsError;

  @override
  Future<ReminderPermission> requestPermission() async {
    asked += 1;
    await requestGate?.future;
    final error = requestError;
    requestError = null;
    if (error != null) throw error;
    return current = answer;
  }

  @override
  Future<void> openSettings() async {
    settingsOpened += 1;
    await settingsGate?.future;
    final error = settingsError;
    settingsError = null;
    if (error != null) throw error;
  }
}

List<Reminder> _some() => [
  reminder(
    'dentist',
    text: 'Call the dentist',
    dueAt: DateTime(2026, 12, 30, 9),
  ),
  reminder('milk', text: 'Buy milk', peer: 'sam'),
  reminder('plants', text: 'Water the plants', dueAt: DateTime(2027, 1, 1, 9)),
  reminder('old', text: 'Post the letter', doneAt: DateTime(2026, 12, 29, 8)),
];

void main() {
  testWidgets('loading, then an error with Retry, then the list', (
    tester,
  ) async {
    final repository = FakeRemindersRepository(_some())..silent = true;
    final loading = ReminderApp(repository);
    await loading.pump(tester, settle: false);
    expect(find.byType(RelayLoadingView), findsOneWidget);
    expect(find.text('New reminder'), findsNothing);
    await tester.pumpWidget(const SizedBox());

    repository
      ..silent = false
      ..watchError = const RelayFailure(RelayErrorCode.storage);
    await ReminderApp(repository).pump(tester);
    expect(
      find.text('Your local data couldn\'t be opened. Try again.'),
      findsOneWidget,
    );
    repository.watchError = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('Buy milk'), findsOneWidget);
  });

  testWidgets('with no reminder it explains what they are', (tester) async {
    await ReminderApp(
      FakeRemindersRepository(),
      alerts: FakeReminderAlerts(current: ReminderPermission.ask),
    ).pump(tester);
    expect(find.byType(RelayEmptyView), findsOneWidget);
    expect(find.text('Nothing planned'), findsOneWidget);
    expect(find.text('New reminder'), findsOneWidget);
    // Nobody was asked yet, so nothing is wrong.
    expect(find.textContaining('can\'t alert you'), findsNothing);
  });

  testWidgets('shows now, coming up and the folded done ones', (tester) async {
    await ReminderApp(FakeRemindersRepository(_some()))
        .pump(tester, size: const Size(392, 1200));
    double top(String text) => tester.getTopLeft(find.text(text)).dy;
    expect(top('Now'), lessThan(top('Call the dentist')));
    expect(top('Call the dentist'), lessThan(top('Coming up')));
    expect(top('Coming up'), lessThan(top('Buy milk')));
    expect(top('Buy milk'), lessThan(top('Water the plants')));
    expect(find.text('Yesterday, 09:00'), findsOneWidget);
    expect(find.text('Today, around 18:00'), findsOneWidget);
    expect(find.text('Tomorrow, around 09:00'), findsOneWidget);
    expect(find.text('with @sam'), findsOneWidget);
    expect(find.text('only you'), findsNWidgets(2));
    // Only what is due has the two buttons.
    expect(find.text('Later'), findsOneWidget);
    expect(find.textContaining('some minutes late'), findsOneWidget);

    expect(find.text('Post the letter'), findsNothing);
    await tester.tap(find.text('1 done'));
    await tester.pumpAndSettle();
    expect(find.text('Post the letter'), findsOneWidget);
    expect(find.text('Done: Tue, Dec 29, 08:00'), findsOneWidget);
  });

  testWidgets('a reminder becomes due while the page is open', (tester) async {
    final app = ReminderApp(FakeRemindersRepository([_some()[1]]));
    await app.pump(tester);
    expect(find.text('Now'), findsNothing);
    app.now = DateTime(2026, 12, 31, 18);
    await tester.pump(const Duration(minutes: 1));
    expect(find.text('Now'), findsOneWidget);
    expect(find.text('Today, 18:00'), findsOneWidget);
    expect(find.text('Done'), findsOneWidget);
  });

  testWidgets('a reminder is due at once when the phone wakes up', (
    tester,
  ) async {
    final app = ReminderApp(FakeRemindersRepository([_some()[1]]));
    await app.pump(tester);
    await wakeReminders(tester, app, DateTime(2026, 12, 31, 18, 5));
    expect(find.text('Now'), findsOneWidget);
    expect(find.text('Today, 18:00'), findsOneWidget);
    expect(find.text('Later'), findsOneWidget);
  });

  testWidgets('after waking up the next minute starts on time', (tester) async {
    final app = ReminderApp(FakeRemindersRepository([_some()[1]]));
    await app.pump(tester);
    await wakeReminders(tester, app, DateTime(2026, 12, 31, 17, 59, 40));
    expect(find.text('Now'), findsNothing);
    app.now = DateTime(2026, 12, 31, 18);
    await tester.pump(const Duration(seconds: 20));
    expect(find.text('Now'), findsOneWidget);
  });

  testWidgets('what was done just now is over, also at midnight', (
    tester,
  ) async {
    final repository = FakeRemindersRepository([reminder('milk')]);
    final app = ReminderApp(repository);
    await app.pump(tester);
    repository.set([
      reminder('milk', doneAt: DateTime(2026, 12, 31, 15, 0, 20)),
      reminder('bread', doneAt: DateTime(2027)),
    ]);
    await tester.pumpAndSettle();
    await tapReminderText(tester, '2 done');
    expect(find.text('Done: Today, 15:00'), findsOneWidget);
    expect(find.text('Done: Today, 00:00'), findsOneWidget);
  });

  testWidgets('Done moves it to the done ones and says so', (tester) async {
    final repository = FakeRemindersRepository(_some());
    await ReminderApp(repository).pump(tester);
    await tapReminderButton(tester, 'Done');
    expect(repository.calls, ['done dentist']);
    expect(find.text('Done: Call the dentist'), findsOneWidget);
    expect(find.text('Now'), findsNothing);
    expect(find.text('2 done'), findsOneWidget);
  });

  testWidgets('Later offers the quick times with what they mean', (
    tester,
  ) async {
    final repository = FakeRemindersRepository(_some());
    await ReminderApp(repository).pump(tester);
    await tapReminderText(tester, 'Later');
    expect(find.text('Remind me later'), findsOneWidget);
    expect(find.text('Today, around 16:00'), findsOneWidget);
    await tapReminderText(tester, 'This evening');
    expect(repository.calls, ['move dentist']);
    expect(repository.reminders.first.dueAt, DateTime(2026, 12, 31, 18));
    expect(find.text('New time: Today, around 18:00'), findsOneWidget);
  });

  testWidgets('a time that is over already is told, not set', (tester) async {
    final repository = FakeRemindersRepository(_some());
    final app = ReminderApp(repository);
    await app.pump(tester);
    await tapReminderText(tester, 'Later');
    await tapReminderText(tester, 'Pick a time');
    await tapReminderText(tester, 'OK');
    app.now = DateTime(2026, 12, 31, 17);
    await tapReminderText(tester, 'OK');
    expect(
      find.text('That time has passed. Choose a later one.'),
      findsOneWidget,
    );
    expect(repository.calls, isEmpty);
  });

  testWidgets('one that is years ahead can get another time', (tester) async {
    final repository = FakeRemindersRepository([
      reminder('far', peer: 'sam', dueAt: DateTime(2031, 3, 5, 10)),
    ]);
    await ReminderApp(repository).pump(tester);
    await tapReminderText(tester, 'Reminder far');
    await tapReminderText(tester, 'Change time');
    await tapReminderText(tester, 'Pick a time');
    expect(tester.takeException(), isNull);
    // Its own day is the last one the calendar has.
    await tapReminderText(tester, '4');
    await tapReminderText(tester, 'OK');
    await tapReminderText(tester, 'OK');
    expect(repository.reminders.single.dueAt, DateTime(2031, 3, 4, 10));
  });

  testWidgets('a tap on a shared one opens its chat', (tester) async {
    final app = ReminderApp(FakeRemindersRepository(_some()));
    await app.pump(tester);
    await tapReminderText(tester, 'Buy milk');
    expect(find.text('Change time'), findsOneWidget);
    await tapReminderText(tester, 'Open the chat');
    expect(app.opened, ['c-sam']);
  });

  testWidgets('a private one has no chat; deleting asks first', (tester) async {
    final repository = FakeRemindersRepository(_some());
    await ReminderApp(repository).pump(tester);
    await tapReminderText(tester, 'Water the plants');
    expect(find.text('Open the chat'), findsNothing);
    await tapReminderText(tester, 'Delete');
    expect(find.text('Delete this reminder?'), findsOneWidget);
    await tapReminderText(tester, 'Cancel');
    expect(repository.calls, isEmpty);

    await tapReminderText(tester, 'Water the plants');
    await tapReminderText(tester, 'Delete');
    await tapReminderText(tester, 'Delete');
    expect(repository.calls, ['delete plants']);
    expect(find.text('Water the plants'), findsNothing);
    expect(find.text('Reminder deleted'), findsOneWidget);
  });

  testWidgets('a done one can only be deleted', (tester) async {
    await ReminderApp(FakeRemindersRepository(_some())).pump(tester);
    await tapReminderText(tester, '1 done');
    await tapReminderText(tester, 'Post the letter');
    expect(find.text('Change time'), findsNothing);
    expect(find.text('Delete'), findsOneWidget);
  });

  testWidgets('a change that fails is told in words', (tester) async {
    final repository = FakeRemindersRepository(_some())
      ..fail = StateError('secret detail');
    await ReminderApp(repository).pump(tester);
    await tapReminderButton(tester, 'Done');
    expect(find.text('That didn\'t work. Try again.'), findsOneWidget);
    expect(find.text('Call the dentist'), findsOneWidget);
  });

  group('alerts', () {
    testWidgets('a no shows the banner with the way to the settings', (
      tester,
    ) async {
      final alerts = FakeReminderAlerts(current: ReminderPermission.denied);
      await ReminderApp(
        FakeRemindersRepository(_some()),
        alerts: alerts,
      ).pump(tester);
      expect(
        find.text('Relay can\'t alert you. The list still works.'),
        findsOneWidget,
      );
      await tapReminderText(tester, 'Open settings');
      expect(alerts.settingsOpened, 1);

      // Coming back from the settings reads it again.
      alerts.current = ReminderPermission.granted;
      for (final state in [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.inactive,
        AppLifecycleState.resumed,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pumpAndSettle();
      expect(find.textContaining('can\'t alert you'), findsNothing);
    });

    testWidgets('who was never asked can turn them on', (tester) async {
      final alerts = FakeReminderAlerts(current: ReminderPermission.ask);
      await ReminderApp(
        FakeRemindersRepository(_some()),
        alerts: alerts,
      ).pump(tester);
      await tapReminderText(tester, 'Turn on');
      expect(alerts.asked, 1);
      expect(find.textContaining('can\'t alert you'), findsNothing);
    });

    testWidgets('a double tap on the banner asks once', (tester) async {
      final askAlerts = _SlowReminderAlerts(current: ReminderPermission.ask);
      final askGate = askAlerts.requestGate = Completer<void>();
      await ReminderApp(
        FakeRemindersRepository(_some()),
        alerts: askAlerts,
      ).pump(tester);
      final turnOn = find.text('Turn on');
      await tester.ensureVisible(turnOn);
      await tester.pumpAndSettle();
      final turnOnCenter = tester.getCenter(turnOn);
      await tester.tapAt(turnOnCenter);
      await tester.pump();
      expect(
        tester
            .widget<RelayButton>(find.widgetWithText(RelayButton, 'Turn on'))
            .onPressed,
        isNull,
      );
      await tester.tapAt(turnOnCenter);
      await tester.pump();
      askGate.complete();
      await tester.pumpAndSettle();
      expect(askAlerts.asked, 1);

      await tester.pumpWidget(const SizedBox());

      final deniedAlerts = _SlowReminderAlerts(
        current: ReminderPermission.denied,
      );
      final settingsGate = deniedAlerts.settingsGate = Completer<void>();
      await ReminderApp(
        FakeRemindersRepository(_some()),
        alerts: deniedAlerts,
      ).pump(tester);
      final openSettings = find.text('Open settings');
      await tester.ensureVisible(openSettings);
      await tester.pumpAndSettle();
      final settingsCenter = tester.getCenter(openSettings);
      await tester.tapAt(settingsCenter);
      await tester.pump();
      expect(
        tester
            .widget<RelayButton>(
              find.widgetWithText(RelayButton, 'Open settings'),
            )
            .onPressed,
        isNull,
      );
      await tester.tapAt(settingsCenter);
      await tester.pump();
      settingsGate.complete();
      await tester.pumpAndSettle();
      expect(deniedAlerts.settingsOpened, 1);
      expect(
        tester
            .widget<RelayButton>(
              find.widgetWithText(RelayButton, 'Open settings'),
            )
            .onPressed,
        isNotNull,
      );
    });

    testWidgets('after an error it works again', (tester) async {
      final askAlerts = _SlowReminderAlerts(current: ReminderPermission.ask)
        ..requestError = StateError('boom');
      await ReminderApp(
        FakeRemindersRepository(_some()),
        alerts: askAlerts,
      ).pump(tester);
      await tapReminderText(tester, 'Turn on');
      expect(askAlerts.asked, 1);
      expect(find.text('Turn on'), findsOneWidget);
      await tapReminderText(tester, 'Turn on');
      expect(askAlerts.asked, 2);
      expect(find.textContaining('can\'t alert you'), findsNothing);

      await tester.pumpWidget(const SizedBox());

      final deniedAlerts = _SlowReminderAlerts(
        current: ReminderPermission.denied,
      )..settingsError = StateError('boom');
      await ReminderApp(
        FakeRemindersRepository(_some()),
        alerts: deniedAlerts,
      ).pump(tester);
      await tapReminderText(tester, 'Open settings');
      expect(deniedAlerts.settingsOpened, 1);
      await tapReminderText(tester, 'Open settings');
      expect(deniedAlerts.settingsOpened, 2);
    });
  });

  group('opened from an alert', () {
    final many = [
      for (var i = 0; i < 20; i += 1)
        reminder('r$i', dueAt: DateTime(2026, 12, 30, 9, i)),
      reminder('old', text: 'Old one', doneAt: DateTime(2026, 12, 30)),
    ];

    testWidgets('marks that reminder and scrolls to it', (tester) async {
      final semantics = tester.ensureSemantics();
      await ReminderApp(FakeRemindersRepository(many))
          .pump(tester, open: 'r12');
      final card = find.ancestor(
        of: find.text('From your alert'),
        matching: find.byType(ReminderListCard),
      );
      expect(tester.widget<ReminderListCard>(card).reminder.id, 'r12');
      expect(tester.getTopLeft(card).dy, inInclusiveRange(56, 400));
      expect(
        tester
            .getSemantics(find.text('Reminder r12'))
            .flagsCollection
            .isSelected
            .toBoolOrNull(),
        isTrue,
      );
      semantics.dispose();
    });

    testWidgets('unfolds the done ones for a done one', (tester) async {
      await ReminderApp(FakeRemindersRepository(many))
          .pump(tester, open: 'old');
      expect(find.text('Old one').hitTestable(), findsOneWidget);
    });

    testWidgets('one that is gone changes nothing', (tester) async {
      await ReminderApp(FakeRemindersRepository(many))
          .pump(tester, open: 'gone');
      expect(find.text('From your alert'), findsNothing);
      expect(tester.takeException(), isNull);
    });
  });
}
