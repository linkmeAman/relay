import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/presentation/widgets/reminder_card.dart';

import '../../../support/reminder_app.dart';

final _offer = ReminderOffer(
  id: 'milk',
  text: 'Buy milk',
  dueAt: DateTime(2026, 12, 31, 18),
  conversationId: 'c-sam',
);

Widget _card({
  bool sentByMe = false,
  bool shown = true,
  String? peerHandle = 'sam',
  bool peerDeleted = false,
}) => Scaffold(
  body: ListView(
    children: [
      if (shown)
        ReminderCard(
          offer: _offer,
          sentByMe: sentByMe,
          peerHandle: peerHandle,
          peerDeleted: peerDeleted,
        ),
    ],
  ),
);

void main() {
  late FakeRemindersRepository repository;
  late FakeReminderAlerts alerts;

  setUp(() {
    repository = FakeRemindersRepository([reminder('a')]);
    alerts = FakeReminderAlerts();
  });

  Future<ReminderApp> pump(
    WidgetTester tester, {
    bool sentByMe = false,
    String? peerHandle = 'sam',
    bool peerDeleted = false,
    DateTime? now,
  }) async {
    final app = ReminderApp(
      repository,
      alerts: alerts,
      now: now,
      home: _card(
        sentByMe: sentByMe,
        peerHandle: peerHandle,
        peerDeleted: peerDeleted,
      ),
    );
    await app.pump(tester);
    return app;
  }

  testWidgets('an offer can be added, and then done', (tester) async {
    final semantics = tester.ensureSemantics();
    await pump(tester);
    expect(find.text('Today, around 18:00'), findsOneWidget);
    expect(find.text('For both of you.'), findsOneWidget);
    expect(
      tester.getSemantics(find.text('Buy milk')).label,
      'Reminder from @sam\nBuy milk\nToday, around 18:00\nFor both of you.',
    );

    await tapReminderText(tester, 'Add to my reminders');
    expect(repository.calls, ['accept milk']);
    expect(find.text('It\'s on your list.'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsNothing);
    expect(find.text('Reminder set: Today, around 18:00'), findsOneWidget);

    await tapReminderText(tester, 'Done');
    expect(repository.calls.last, 'done milk');
    // Only the word is left, not the button.
    expect(find.text('Done'), findsOneWidget);
    expect(find.byType(FilledButton), findsNothing);
    semantics.dispose();
  });

  testWidgets('adding the first one asks for the alerts', (tester) async {
    repository = FakeRemindersRepository();
    alerts = FakeReminderAlerts(current: ReminderPermission.ask);
    await pump(tester);
    await tapReminderText(tester, 'Add to my reminders');
    await tapReminderText(tester, 'Continue');
    expect(alerts.asked, 1);
  });

  testWidgets('adding asks nothing when the account changed meanwhile', (
    tester,
  ) async {
    repository = FakeRemindersRepository();
    alerts = FakeReminderAlerts(current: ReminderPermission.ask);
    final permission = alerts.permissionGate = Completer<void>();
    final app = await pump(tester);
    await tester.tap(find.text('Add to my reminders'));
    await tester.pumpAndSettle();
    expect(repository.calls, ['accept milk']);
    app.signIn(tester, 'other');
    permission.complete();
    await tester.pumpAndSettle();
    expect(find.text('Let Relay alert you?'), findsNothing);
    expect(find.textContaining('Reminder set'), findsNothing);
  });

  testWidgets('No thanks hides the buttons and tells nobody', (tester) async {
    await pump(tester);
    await tapReminderText(tester, 'No thanks');
    expect(find.text('Not added. Nobody is told.'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsNothing);
    expect(repository.calls, isEmpty);

    // The next visit offers it again.
    await tester.pumpWidget(const SizedBox());
    await pump(tester);
    expect(find.text('Add to my reminders'), findsOneWidget);
  });

  testWidgets('my own never says whether it was added', (tester) async {
    repository = FakeRemindersRepository([
      reminder('milk', text: 'Buy milk', peer: 'sam'),
    ]);
    await pump(tester, sentByMe: true);
    expect(find.text('For both of you. @sam can add it.'), findsOneWidget);
    expect(find.text('Done'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsNothing);
  });

  testWidgets('a deleted person is named so and can add nothing', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await pump(tester, peerHandle: 'gone-1234', peerDeleted: true);
    expect(
      tester.getSemantics(find.text('Buy milk')).label,
      startsWith('Reminder from Deleted user\n'),
    );

    for (final list in [
      <Reminder>[],
      [reminder('milk', text: 'Buy milk', peer: 'sam')],
    ]) {
      await tester.pumpWidget(const SizedBox());
      repository = FakeRemindersRepository(list);
      await pump(
        tester,
        sentByMe: true,
        peerHandle: 'gone-1234',
        peerDeleted: true,
      );
      expect(find.text('For both of you.'), findsOneWidget);
      expect(find.textContaining('can add it'), findsNothing);
    }
    semantics.dispose();
  });

  testWidgets('a person not known yet is not called deleted', (tester) async {
    final semantics = tester.ensureSemantics();
    await pump(tester, peerHandle: null);
    expect(
      tester.getSemantics(find.text('Buy milk')).label,
      'Reminder\nBuy milk\nToday, around 18:00\nFor both of you.',
    );
    await tester.pumpWidget(const SizedBox());
    await pump(tester, sentByMe: true, peerHandle: null);
    expect(find.text('For both of you.'), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('an offer has passed at once when the phone wakes up', (
    tester,
  ) async {
    final app = await pump(tester);
    await wakeReminders(tester, app, DateTime(2026, 12, 31, 18, 5));
    expect(find.text('Today, 18:00'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsNothing);
  });

  testWidgets('shows the time of my own list after I moved it', (tester) async {
    repository = FakeRemindersRepository([
      reminder(
        'milk',
        text: 'Buy milk',
        peer: 'sam',
        dueAt: DateTime(2027, 1, 1, 9),
      ),
    ]);
    await pump(tester);
    expect(find.text('Tomorrow, around 09:00'), findsOneWidget);
    expect(find.text("It's on your list."), findsOneWidget);
    expect(find.text('Done'), findsOneWidget);
  });

  for (final own in [
    reminder(
      'milk',
      text: 'Private text',
      peer: 'sam',
      dueAt: DateTime(2027, 1, 1, 9),
    ),
    reminder(
      'milk',
      text: 'Buy milk',
      peer: 'alex',
      dueAt: DateTime(2027, 1, 1, 9),
    ),
    reminder('milk', text: 'Buy milk', peer: 'sam', shared: false),
  ]) {
    testWidgets('a mismatched reminder is unknown: '
        '${own.peerHandle} ${own.text} shared=${own.shared}', (tester) async {
      repository = FakeRemindersRepository([own]);
      await pump(tester);
      expect(find.text('Buy milk'), findsOneWidget);
      expect(find.text('Today, around 18:00'), findsOneWidget);
      expect(find.text('For both of you.'), findsOneWidget);
      expect(find.text('Add to my reminders'), findsNothing);
      expect(find.text('No thanks'), findsNothing);
      expect(find.text('Done'), findsNothing);
      if (own.text != 'Buy milk') {
        expect(find.text(own.text), findsNothing);
      }
    });
  }

  testWidgets('an offer whose time is over has no buttons', (tester) async {
    final app = await pump(tester);
    app.now = DateTime(2026, 12, 31, 18);
    await tester.pump(const Duration(minutes: 1));
    expect(find.text('This time has passed.'), findsOneWidget);
    expect(find.text('Today, 18:00'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsNothing);
  });

  testWidgets('until my list is read there is nothing to tap', (tester) async {
    repository.silent = true;
    await pump(tester);
    expect(find.text('Buy milk'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsNothing);
  });

  testWidgets('a full list is told', (tester) async {
    repository.fail = const ReminderFailure(ReminderProblem.full);
    await pump(tester);
    await tapReminderText(tester, 'Add to my reminders');
    expect(find.textContaining('100 open reminders'), findsOneWidget);
    expect(find.text('Add to my reminders'), findsOneWidget);
  });

  testWidgets('the done message is a small card', (tester) async {
    await ReminderApp(
      repository,
      home: const Scaffold(body: ReminderDoneCard(text: 'Buy milk')),
    ).pump(tester);
    expect(find.text('Done: Buy milk'), findsOneWidget);
  });
}
