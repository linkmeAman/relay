import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/reminders/application/reminder_actions.dart';
import 'package:relay/features/reminders/application/reminders_providers.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';

import '../../../support/reminder_fakes.dart';

void main() {
  late FakeRemindersRepository repository;
  late ProviderContainer container;
  late ReminderActions actions;

  setUp(() {
    repository = FakeRemindersRepository([reminder('a')]);
    container = ProviderContainer(overrides: reminderOverrides(repository));
    addTearDown(container.dispose);
    container.listen(reminderActionsProvider, (_, _) {});
    actions = container.read(reminderActionsProvider.notifier);
  });

  Matcher failsWith(ReminderProblem problem) => throwsA(
    isA<ReminderFailure>().having((e) => e.problem, 'problem', problem),
  );

  final later = reminderToday.add(const Duration(hours: 1));

  test('adds a cleaned text, with the chat it belongs to', () async {
    final added = await actions.add(
      text: ' Buy \n milk ',
      dueAt: later,
      chat: const ReminderChat(conversationId: 'c-sam', peerHandle: 'sam'),
      shared: true,
    );
    expect(added.text, 'Buy milk');
    expect(added.conversationId, 'c-sam');
    expect(added.shared, isTrue);
  });

  test('refuses what the engine would refuse, without asking it', () async {
    await expectLater(
      actions.add(text: ' \n', dueAt: later),
      failsWith(ReminderProblem.textEmpty),
    );
    await expectLater(
      actions.add(text: 'a' * 201, dueAt: later),
      failsWith(ReminderProblem.textTooLong),
    );
    await expectLater(
      actions.add(text: 'a', dueAt: reminderToday),
      failsWith(ReminderProblem.timePast),
    );
    await expectLater(
      actions.move('a', reminderToday),
      failsWith(ReminderProblem.timePast),
    );
    expect(repository.calls, isEmpty);
    expect(container.read(reminderActionsProvider), isEmpty);
  });

  test('a second tap while the first one runs does nothing', () async {
    final gate = repository.gate = Completer<void>();
    final first = actions.done('a');
    expect(container.read(reminderActionsProvider), {'a'});
    expect(await actions.done('a'), isFalse);
    gate.complete();
    expect(await first, isTrue);
    expect(repository.calls, ['done a']);
    expect(container.read(reminderActionsProvider), isEmpty);
  });

  test('a failed change is told and can be tried again', () async {
    repository.fail = const ReminderFailure(ReminderProblem.full);
    const offer = ReminderFailure(ReminderProblem.full);
    expect(offer.toString(), 'ReminderFailure(full)');
    await expectLater(
      actions.accept(
        ReminderOffer(
          id: 'b',
          text: 'Buy milk',
          dueAt: later,
          conversationId: 'c-sam',
        ),
      ),
      failsWith(ReminderProblem.full),
    );
    expect(container.read(reminderActionsProvider), isEmpty);
    expect(await actions.delete('a'), isTrue);
    expect(repository.reminders, isEmpty);
  });

  test('now moves on at the start of every minute', () {
    fakeAsync((async) {
      final start = DateTime(2026, 12, 31, 15, 0, 20);
      final container = ProviderContainer(
        overrides: [
          reminderClockProvider.overrideWithValue(
            () => start.add(async.elapsed),
          ),
        ],
      );
      final seen = <DateTime>[];
      container.listen(reminderNowProvider, (_, now) => seen.add(now));
      async.elapse(const Duration(seconds: 39));
      expect(seen, isEmpty);
      async.elapse(const Duration(seconds: 61));
      expect(seen, [
        DateTime(2026, 12, 31, 15, 1),
        DateTime(2026, 12, 31, 15, 2),
      ]);
      container.dispose();
      expect(async.pendingTimers, isEmpty);
    });
  });
}
