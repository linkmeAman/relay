import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/presentation/widgets/new_reminder_sheet.dart';
import 'package:relay/features/reminders/presentation/widgets/reminder_card.dart';
import 'package:relay/features/reminders/presentation/widgets/reminders_tile.dart';

import '../../../support/reminder_app.dart';

/// UID-007 to UID-011 and right-to-left on small phones (360x640, and 320 dp
/// wide at 200% text).
void main() {
  final long = List.filled(16, 'remember').join(' ');
  final some = [
    reminder('due', text: long, dueAt: DateTime(2026, 12, 30, 9), peer: 'sam'),
    reminder('next', text: 'Buy milk', peer: 'a_very_long_username_123'),
    reminder('own', text: 'W' * 60, dueAt: DateTime(2027, 1, 4, 9)),
    reminder('done', text: 'Post the letter', doneAt: DateTime(2026, 12, 30)),
  ];
  final offer = ReminderOffer(
    id: 'offer',
    text: 'Buy milk',
    dueAt: DateTime(2026, 12, 31, 18),
    conversationId: 'c-sam',
  );

  Widget parts({required bool large}) => Scaffold(
    body: ListView(
      children: [
        // As the Chats page places it: beside another tile and as tall as that,
        // or over the whole width with large text.
        if (large)
          RemindersTile(onTap: () {})
        else
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Expanded(child: RemindersTile(onTap: () {})),
                const Expanded(child: SizedBox(height: 160)),
              ],
            ),
          ),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: FractionallySizedBox(
            widthFactor: 0.78,
            child: ReminderCard(
              offer: offer,
              sentByMe: false,
              peerHandle: 'sam',
            ),
          ),
        ),
        const ReminderDoneCard(text: 'Buy milk'),
      ],
    ),
  );

  Widget opener() => Scaffold(
    body: Builder(
      builder: (context) => Center(
        child: TextButton(
          onPressed: () => unawaited(
            NewReminderSheet.show(
              context,
              chat: const ReminderChat(
                conversationId: 'c-sam',
                peerHandle: 'sam',
              ),
            ),
          ),
          child: const Text('open'),
        ),
      ),
    ),
  );

  /// Lays out on the small phone, then checks on a tall one of the same width:
  /// a control that is scrolled half out of sight counts as too small.
  Future<void> meetsGuidelines(WidgetTester tester) async {
    expect(tester.takeException(), isNull);
    final phone = tester.view.physicalSize;
    tester.view.physicalSize = Size(phone.width, 2400);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    for (final guideline in [
      androidTapTargetGuideline,
      labeledTapTargetGuideline,
      textContrastGuideline,
    ]) {
      await expectLater(tester, meetsGuideline(guideline));
    }
    tester.view.physicalSize = phone;
    await tester.pumpAndSettle();
  }

  for (final (name, size, scale, direction) in [
    ('360x640', const Size(360, 640), 1.0, null),
    ('320x640 at 200%', const Size(320, 640), 2.0, null),
    ('360x640 right to left', const Size(360, 640), 1.3, TextDirection.rtl),
  ]) {
    // The colours don't depend on the size: every look once is enough.
    for (final look
        in direction == null && scale == 1
            ? RelayLook.values
            : [RelayLook.fresh]) {
      Future<void> pump(WidgetTester tester, Widget? home) =>
          ReminderApp(
            FakeRemindersRepository(some),
            alerts: FakeReminderAlerts(current: ReminderPermission.denied),
            home: home,
          ).pump(
            tester,
            size: size,
            textScale: scale,
            direction: direction,
            look: look,
          );

      testWidgets('the list, $name ${look.name}', (tester) async {
        final semantics = tester.ensureSemantics();
        await pump(tester, null);
        await meetsGuidelines(tester);
        await tapReminderText(tester, '1 done');
        await meetsGuidelines(tester);
        semantics.dispose();
      });

      testWidgets('the options and times, $name ${look.name}', (tester) async {
        final semantics = tester.ensureSemantics();
        await pump(tester, null);
        await tapReminderText(tester, 'Buy milk');
        await meetsGuidelines(tester);
        await tapReminderText(tester, 'Change time');
        await meetsGuidelines(tester);
        await tapReminderText(tester, 'Pick a time');
        expect(tester.takeException(), isNull);
        await tapReminderText(tester, 'OK');
        expect(tester.takeException(), isNull);
        semantics.dispose();
      });

      testWidgets('the new sheet, $name ${look.name}', (tester) async {
        final semantics = tester.ensureSemantics();
        await pump(tester, opener());
        await tapReminderText(tester, 'open');
        await tapReminderText(tester, 'Set reminder');
        await tapReminderText(tester, 'Both of us');
        await meetsGuidelines(tester);
        await tapReminderText(tester, 'Tomorrow morning');
        await meetsGuidelines(tester);
        semantics.dispose();
      });

      testWidgets('tile and cards, $name ${look.name}', (tester) async {
        final semantics = tester.ensureSemantics();
        await pump(tester, parts(large: scale > 1));
        await meetsGuidelines(tester);
        semantics.dispose();
      });
    }
  }

  testWidgets('no page, no reminders: the empty page at 320 dp and 200%', (
    tester,
  ) async {
    await ReminderApp(FakeRemindersRepository())
        .pump(tester, size: const Size(320, 640), textScale: 2);
    await meetsGuidelines(tester);
  });

  testWidgets('the discard dialog at 320 wide with 200% text', (tester) async {
    final semantics = tester.ensureSemantics();
    await ReminderApp(
      FakeRemindersRepository(some),
      alerts: FakeReminderAlerts(current: ReminderPermission.denied),
      home: opener(),
    ).pump(tester, size: const Size(320, 640), textScale: 2);
    await tapReminderText(tester, 'open');
    await tester.enterText(find.byType(EditableText), 'Buy milk');
    await tester.pumpAndSettle();
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Discard this reminder?'), findsOneWidget);
    await meetsGuidelines(tester);
    semantics.dispose();
  });

  testWidgets('the keyboard alone reaches and uses every control', (
    tester,
  ) async {
    final repository = FakeRemindersRepository([some.first]);
    await ReminderApp(repository).pump(tester);
    final focused = <String>{};
    for (var i = 0; i < 8; i += 1) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pumpAndSettle();
      final context = FocusManager.instance.primaryFocus?.context;
      for (final text in [long, 'Done', 'Later', 'New reminder']) {
        final inside = find.descendant(
          of: find.byElementPredicate((element) => element == context),
          matching: find.text(text),
        );
        if (inside.evaluate().isNotEmpty) focused.add(text);
      }
      if (focused.contains('Done') && repository.calls.isEmpty) {
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pumpAndSettle();
        break;
      }
    }
    expect(focused, containsAll([long, 'Done']));
    expect(repository.calls, ['done due']);
  });
}
