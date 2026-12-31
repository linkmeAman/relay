import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_choice.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/presentation/widgets/new_reminder_sheet.dart';

import '../../../support/reminder_app.dart';

const _sam = ReminderChat(conversationId: 'c-sam', peerHandle: 'sam');

/// A page whose button opens the sheet.
Widget _opener({ReminderChat? chat, String? message}) => Scaffold(
  body: Builder(
    builder: (context) => TextButton(
      onPressed: () => unawaited(
        NewReminderSheet.show(context, chat: chat, message: message),
      ),
      child: const Text('open'),
    ),
  ),
);

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(find.byType(EditableText), text);
  await tester.pumpAndSettle();
}

/// Opens a chat with [open], the go or push of the router.
void _toChat(
  void Function(String name, {Map<String, String> pathParameters}) open,
) => open(
  AppRoutes.conversationName,
  pathParameters: {AppRoutes.conversationIdParam: 'c-sam'},
);

void main() {
  late FakeRemindersRepository repository;
  late FakeReminderAlerts alerts;

  setUp(() {
    repository = FakeRemindersRepository([reminder('a')]);
    alerts = FakeReminderAlerts();
  });

  Future<ReminderApp> open(
    WidgetTester tester, {
    ReminderChat? chat,
    String? message,
    DateTime? now,
  }) async {
    final app = ReminderApp(
      repository,
      alerts: alerts,
      now: now,
      home: _opener(chat: chat, message: message),
    );
    await app.pump(tester);
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
    return app;
  }

  testWidgets('from the list: what and when, never for whom', (tester) async {
    await open(tester);
    expect(find.text('For'), findsNothing);
    await _type(tester, '  Buy milk ');
    await tapReminderText(tester, 'This evening');
    expect(find.text('Today, around 18:00'), findsOneWidget);
    await tapReminderText(tester, 'Set reminder');

    final added = repository.reminders.last;
    expect(added.text, 'Buy milk');
    expect(added.dueAt, DateTime(2026, 12, 31, 18));
    expect(added.shared, isFalse);
    expect(added.conversationId, isNull);
    expect(find.byType(NewReminderSheet), findsNothing);
    expect(find.text('Reminder set: Today, around 18:00'), findsOneWidget);
    expect(alerts.asked, 0, reason: 'it was not the first one');
  });

  testWidgets('what is missing is told, and nothing is sent', (tester) async {
    await open(tester);
    await tapReminderText(tester, 'Set reminder');
    expect(find.text('Write what you want to remember.'), findsOneWidget);
    expect(find.text('Choose a time.'), findsOneWidget);
    expect(repository.calls, isEmpty);

    await _type(tester, 'Buy milk');
    expect(find.text('Write what you want to remember.'), findsNothing);
    await tapReminderText(tester, 'In 1 hour');
    expect(find.text('Choose a time.'), findsNothing);
    await _type(tester, 'a' * 201);
    await tapReminderText(tester, 'Set reminder');
    expect(
      find.text('That\'s too long. Use at most 200 characters.'),
      findsOneWidget,
    );
    expect(repository.calls, isEmpty);
  });

  testWidgets('in a chat it is private until Both of us is chosen', (
    tester,
  ) async {
    await open(tester, chat: _sam);
    expect(find.text('Only you see it.'), findsOneWidget);
    await _type(tester, 'Buy milk');
    await tapReminderText(tester, 'Tomorrow morning');
    await tapReminderText(tester, 'Both of us');
    expect(
      find.text('@sam gets a card in this chat and can add it.'),
      findsOneWidget,
    );
    await tapReminderText(tester, 'Set reminder');
    final added = repository.reminders.last;
    expect(added.shared, isTrue);
    expect(added.conversationId, 'c-sam');
    expect(added.dueAt, DateTime(2027, 1, 1, 9));
  });

  testWidgets('a chat that takes no message has no choice', (tester) async {
    await open(
      tester,
      chat: const ReminderChat(
        conversationId: 'c-sam',
        peerHandle: 'sam',
        canShare: false,
      ),
    );
    expect(find.text('For'), findsNothing);
  });

  testWidgets('from a message the text is there, cut at a word', (
    tester,
  ) async {
    await open(tester, chat: _sam, message: List.filled(60, 'milk').join('\n'));
    final text = tester
        .widget<EditableText>(find.byType(EditableText))
        .controller
        .text;
    expect(text, List.filled(40, 'milk').join(' '));
    // The keyboard stays away: only the time is missing.
    expect(tester.testTextInput.isVisible, isFalse);
  });

  testWidgets('in the evening the quick times change', (tester) async {
    await open(tester, now: DateTime(2026, 12, 31, 17));
    expect(find.text('Tonight 21:00'), findsOneWidget);
    expect(find.text('This evening'), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await open(tester, now: DateTime(2026, 12, 31, 20, 30));
    expect(find.textContaining('evening'), findsNothing);
    expect(find.textContaining('Tonight'), findsNothing);
    expect(find.text('Tomorrow morning'), findsOneWidget);
  });

  testWidgets('a picked time is shown in words and marks Pick a time', (
    tester,
  ) async {
    await open(tester);
    await tapReminderText(tester, 'Pick a time');
    await tapReminderText(tester, 'OK');
    await tapReminderText(tester, 'OK');
    // The clock starts one hour from now.
    expect(find.text('Today, around 16:00'), findsOneWidget);
    expect(
      tester
          .widget<RelayChoiceChip>(
            find.widgetWithText(RelayChoiceChip, 'Pick a time'),
          )
          .selected,
      isTrue,
    );
  });

  testWidgets('closing the calendar keeps the time that was chosen', (
    tester,
  ) async {
    await open(tester);
    await tapReminderText(tester, 'This evening');
    await tapReminderText(tester, 'Pick a time');
    await tapReminderText(tester, 'Cancel');
    expect(find.text('Today, around 18:00'), findsOneWidget);
  });

  testWidgets('the times are right at once when the phone wakes up', (
    tester,
  ) async {
    final app = await open(tester);
    expect(find.text('This evening'), findsOneWidget);
    await wakeReminders(tester, app, DateTime(2026, 12, 31, 17));
    expect(find.text('This evening'), findsNothing);
    expect(find.text('Tonight 21:00'), findsOneWidget);
  });

  testWidgets('a time that passed while the sheet was open', (tester) async {
    final app = await open(tester);
    await _type(tester, 'Buy milk');
    await tapReminderText(tester, 'In 1 hour');
    app.now = DateTime(2026, 12, 31, 16, 30);
    await tapReminderText(tester, 'Set reminder');
    expect(
      find.text('That time has passed. Choose a later one.'),
      findsOneWidget,
    );
    expect(repository.calls, isEmpty);
  });

  testWidgets('every problem has its sentence, and the words stay', (
    tester,
  ) async {
    await open(tester, chat: _sam);
    await _type(tester, 'Buy milk');
    await tapReminderText(tester, 'In 1 hour');
    for (final (problem, sentence) in [
      (
        const ReminderFailure(ReminderProblem.full),
        'You have 100 open reminders. Finish or delete one first.',
      ),
      (
        const ReminderFailure(ReminderProblem.cannotShare),
        'You can\'t send a card to this chat. Set it only for you.',
      ),
      (StateError('secret'), 'That didn\'t work. Try again.'),
    ]) {
      repository.fail = problem;
      await tapReminderText(tester, 'Set reminder');
      expect(find.text(sentence), findsOneWidget);
      expect(find.text('Buy milk'), findsOneWidget);
    }
    await tapReminderText(tester, 'Set reminder');
    expect(find.byType(NewReminderSheet), findsNothing);
  });

  testWidgets('a double tap sets one reminder', (tester) async {
    await open(tester);
    await _type(tester, 'Buy milk');
    await tapReminderText(tester, 'In 1 hour');
    final gate = repository.gate = Completer<void>();
    final button = find.text('Set reminder');
    await tester.ensureVisible(button);
    await tester.pumpAndSettle();
    final place = tester.getCenter(button);
    await tester.tapAt(place);
    await tester.pump();
    await tester.tapAt(place);
    await tester.pump();
    gate.complete();
    await tester.pumpAndSettle();
    expect(repository.calls, ['add']);
  });

  testWidgets('it can\'t be closed while it saves', (tester) async {
    await open(tester);
    await _type(tester, 'Buy milk');
    await tapReminderText(tester, 'In 1 hour');
    final gate = repository.gate = Completer<void>();
    final button = find.text('Set reminder');
    await tester.ensureVisible(button);
    await tester.pumpAndSettle();
    await tester.tap(button);
    await tester.pump();

    Future<void> stays() async {
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(NewReminderSheet), findsOneWidget);
    }

    await tester.binding.handlePopRoute();
    await stays();
    await tester.tapAt(const Offset(180, 4));
    await stays();
    await tester.flingFrom(
      tester.getTopLeft(find.text('New reminder')),
      const Offset(0, 400),
      2000,
    );
    await stays();

    gate.complete();
    await tester.pumpAndSettle();
    expect(find.byType(NewReminderSheet), findsNothing);
    expect(find.text('Reminder set: Today, around 16:00'), findsOneWidget);
    expect(repository.calls, ['add']);
  });

  testWidgets('it closes by back and beside it when nothing is saved', (
    tester,
  ) async {
    await open(tester);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.byType(NewReminderSheet), findsNothing);
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
    await tester.tapAt(const Offset(180, 4));
    await tester.pumpAndSettle();
    expect(find.byType(NewReminderSheet), findsNothing);
  });

  testWidgets('nothing of my own is written: it closes at once', (
    tester,
  ) async {
    for (final (message, typed) in [
      (null, '   '),
      ('Bring the tent', null),
      ('Bring the tent', 'Bring the tent '),
    ]) {
      await open(tester, message: message);
      if (typed != null) await _type(tester, typed);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Discard this reminder?'), findsNothing);
      expect(find.byType(NewReminderSheet), findsNothing);
    }
    await open(tester, message: 'Bring the tent');
    await _type(tester, 'Bring the tent and wood');
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Discard this reminder?'), findsOneWidget);
  });

  group('discard confirmation', () {
    for (final (name, close) in [
      ('back', (WidgetTester tester) => tester.binding.handlePopRoute()),
      (
        'tap beside',
        (WidgetTester tester) => tester.tapAt(const Offset(180, 4)),
      ),
    ]) {
      testWidgets('asks on $name; Keep writing keeps all, Discard closes', (
        tester,
      ) async {
        await open(tester, chat: _sam);
        // High enough to have room beside the sheet.
        tester.view.physicalSize = const Size(392, 1000);
        await tester.pumpAndSettle();
        await _type(tester, 'Buy milk');
        await tapReminderText(tester, 'Tomorrow morning');
        await tapReminderText(tester, 'Both of us');

        await close(tester);
        await tester.pumpAndSettle();

        expect(find.text('Discard this reminder?'), findsOneWidget);
        expect(find.text('What you wrote is lost.'), findsOneWidget);
        expect(find.text('Discard'), findsOneWidget);
        expect(find.text('Keep writing'), findsOneWidget);

        await tapReminderText(tester, 'Keep writing');
        expect(find.byType(NewReminderSheet), findsOneWidget);
        expect(find.text('Discard this reminder?'), findsNothing);
        expect(
          tester
              .widget<EditableText>(find.byType(EditableText))
              .controller
              .text,
          'Buy milk',
        );
        expect(find.text('Tomorrow, around 09:00'), findsOneWidget);
        expect(
          find.text('@sam gets a card in this chat and can add it.'),
          findsOneWidget,
        );

        await close(tester);
        await tester.pumpAndSettle();
        await tapReminderText(tester, 'Discard');
        expect(find.byType(NewReminderSheet), findsNothing);
        expect(repository.calls, isEmpty);
      });
    }
  });

  group('the first reminder', () {
    setUp(() {
      repository = FakeRemindersRepository();
      alerts = FakeReminderAlerts(current: ReminderPermission.ask);
    });

    Future<void> setOne(WidgetTester tester) async {
      await open(tester);
      await _type(tester, 'Buy milk');
      await tapReminderText(tester, 'In 1 hour');
      expect(find.text('Let Relay alert you?'), findsNothing);
      await tapReminderText(tester, 'Set reminder');
      expect(repository.reminders, hasLength(1));
      expect(
        find.text('Relay needs your permission to alert you when it\'s time.'),
        findsOneWidget,
      );
      expect(alerts.asked, 0);
    }

    testWidgets('is followed by one sentence and the question', (tester) async {
      await setOne(tester);
      await tapReminderText(tester, 'Continue');
      expect(alerts.asked, 1);
      expect(find.text('Reminder set: Today, around 16:00'), findsOneWidget);
    });

    testWidgets('is asked for when the list is not there yet', (tester) async {
      repository.silent = true;
      await setOne(tester);
    });

    testWidgets('is asked for when the list can\'t be read', (tester) async {
      repository.watchError = const RelayFailure(RelayErrorCode.storage);
      await setOne(tester);
    });

    testWidgets('the second one asks nothing more', (tester) async {
      await setOne(tester);
      await tapReminderText(tester, 'Not now');
      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
      await _type(tester, 'Buy bread');
      await tapReminderText(tester, 'In 1 hour');
      await tapReminderText(tester, 'Set reminder');
      expect(repository.reminders, hasLength(2));
      expect(find.text('Let Relay alert you?'), findsNothing);
      expect(alerts.asked, 0);
    });

    testWidgets('Not now does not ask the system', (tester) async {
      await setOne(tester);
      await tapReminderText(tester, 'Not now');
      expect(alerts.asked, 0);
      expect(find.text('Reminder set: Today, around 16:00'), findsOneWidget);
    });

    /// Taps Set reminder; it saves until the gate opens.
    Future<(ReminderApp, Completer<void>)> saving(WidgetTester tester) async {
      final app = await open(tester);
      await _type(tester, 'Buy milk');
      await tapReminderText(tester, 'In 1 hour');
      final gate = repository.gate = Completer<void>();
      await tester.ensureVisible(find.text('Set reminder'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Set reminder'));
      await tester.pump();
      return (app, gate);
    }

    void saysNothing() {
      expect(repository.calls, ['add']);
      expect(find.text('Let Relay alert you?'), findsNothing);
      expect(find.textContaining('Reminder set'), findsNothing);
    }

    testWidgets('says nothing to another account', (tester) async {
      final (app, gate) = await saving(tester);
      app.signIn(tester, 'other');
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.byType(NewReminderSheet), findsNothing);
      saysNothing();
    });

    testWidgets('says nothing after the account changed at the question', (
      tester,
    ) async {
      final (app, gate) = await saving(tester);
      gate.complete();
      await tester.pumpAndSettle();
      app.signIn(tester, 'other');
      await tapReminderText(tester, 'Not now');
      saysNothing();
    });

    testWidgets('Continue asks nothing after the account changed', (
      tester,
    ) async {
      final (app, gate) = await saving(tester);
      gate.complete();
      await tester.pumpAndSettle();
      app.signIn(tester, 'other');
      await tapReminderText(tester, 'Continue');
      expect(alerts.asked, 0);
      saysNothing();
    });

    for (final (name, leave)
        in <(String, void Function(WidgetTester, ReminderApp))>[
          ('the account changed', (tester, app) => app.signIn(tester, 'other')),
          ('the page was closed', (_, app) => _toChat(app.router.goNamed)),
          (
            'another page was opened',
            (_, app) => _toChat(app.router.pushNamed),
          ),
        ]) {
      testWidgets('asks nothing when $name while the permission was read', (
        tester,
      ) async {
        final permission = alerts.permissionGate = Completer<void>();
        final (app, gate) = await saving(tester);
        gate.complete();
        await tester.pumpAndSettle();
        expect(find.byType(NewReminderSheet), findsNothing);
        leave(tester, app);
        await tester.pumpAndSettle();
        permission.complete();
        await tester.pumpAndSettle();
        expect(alerts.asked, 0);
        saysNothing();
      });
    }

    testWidgets('says nothing over a page that was opened while it saved', (
      tester,
    ) async {
      final (app, gate) = await saving(tester);
      _toChat(app.router.pushNamed);
      await tester.pumpAndSettle();
      gate.complete();
      await tester.pumpAndSettle();
      saysNothing();
      // That page stays, and the sheet under it is gone.
      expect(find.text('open'), findsNothing);
      app.router.pop();
      await tester.pumpAndSettle();
      expect(find.byType(NewReminderSheet), findsNothing);
      expect(find.text('open'), findsOneWidget);
    });

    testWidgets('says nothing when its page was closed', (tester) async {
      final (app, gate) = await saving(tester);
      _toChat(app.router.goNamed);
      await tester.pumpAndSettle();
      gate.complete();
      await tester.pumpAndSettle();
      expect(app.opened, ['c-sam']);
      saysNothing();
    });
  });
}
