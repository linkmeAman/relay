import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/reminders/domain/reminder_card_state.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/domain/reminder_sections.dart';

import '../../../support/reminder_fakes.dart';

void main() {
  test('sorts into now, coming up and done', () {
    final now = reminderToday;
    final sections = ReminderSections.of([
      reminder('later', dueAt: now.add(const Duration(days: 2))),
      reminder('due', dueAt: now),
      reminder('next', dueAt: now.add(const Duration(minutes: 1))),
      reminder('overdue', dueAt: now.subtract(const Duration(days: 1))),
      reminder('done', doneAt: now.subtract(const Duration(days: 2))),
      reminder('just done', doneAt: now),
      reminder('old', doneAt: now.subtract(const Duration(days: 30))),
    ], now);
    List<String> ids(List<Reminder> list) => [for (final r in list) r.id];
    expect(ids(sections.now), ['overdue', 'due']);
    expect(ids(sections.comingUp), ['next', 'later']);
    expect(ids(sections.done), ['just done', 'done']);
    expect(sections.isEmpty, isFalse);
    expect(ReminderSections.of(const [], now).isEmpty, isTrue);
  });

  group('the card in a chat', () {
    ReminderCardState state({
      Reminder? mine,
      bool known = true,
      bool sentByMe = false,
      bool over = false,
      bool refused = false,
    }) => reminderCardState(
      mine: mine,
      known: known,
      sentByMe: sentByMe,
      dueAt: over
          ? reminderToday
          : reminderToday.add(const Duration(minutes: 1)),
      now: reminderToday,
      refused: refused,
    );

    test('offers only what is new to me and still to come', () {
      expect(state(), ReminderCardState.offered);
      expect(state(refused: true), ReminderCardState.refused);
      expect(state(over: true), ReminderCardState.passed);
      expect(state(over: true, refused: true), ReminderCardState.passed);
      expect(state(known: false), ReminderCardState.unknown);
    });

    test('follows my own list, whoever sent it', () {
      for (final sentByMe in [true, false]) {
        expect(
          state(mine: reminder('a'), sentByMe: sentByMe, over: true),
          ReminderCardState.mine,
        );
        expect(
          state(
            mine: reminder('a', doneAt: reminderToday),
            sentByMe: sentByMe,
          ),
          ReminderCardState.done,
        );
      }
    });

    test('my own is never offered to me', () {
      expect(state(sentByMe: true), ReminderCardState.sent);
      expect(state(sentByMe: true, over: true), ReminderCardState.passed);
    });
  });
}
