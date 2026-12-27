import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';

import '../../../support/taste_app.dart';

final _consent = find.textContaining('I have read this and agree');
final _birthDate = find.byKey(const ValueKey('birth-date'));

void main() {
  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, {
    TasteAccess access = const TasteNewcomer(newest: 'm-0'),
  }) async {
    area = FakeTasteRepository(access);
    app = TasteApp(area);
    await app.pump(tester, name: TasteRoutes.joinName);
  }

  Future<void> agree(WidgetTester tester) async {
    await tester.ensureVisible(_consent);
    await tester.tap(_consent);
    await tester.pumpAndSettle();
    await tapText(tester, 'Continue');
  }

  Future<void> enterAge(WidgetTester tester, String date) async {
    await agree(tester);
    await typeInto(tester, 'birth-date', date);
    await tapText(tester, 'Continue');
  }

  Future<void> fillIn(WidgetTester tester) async {
    await typeInto(tester, 'nickname', ' Kiwi ');
    await typeInto(tester, 'city', 'Pune');
  }

  /// The button at the bottom, not the title.
  Future<void> tapJoin(WidgetTester tester) async {
    await tester.tap(find.widgetWithText(RelayButton, 'Join'));
    await tester.pumpAndSettle();
  }

  /// The page never points at the last birth date that is old enough, in any
  /// format: not in words, not as a selection. As one day of an open month it
  /// is there like every other day.
  void expectNoLimit(WidgetTester tester, {required int inTheMonth}) {
    final limit = DateTime(2008, 12, 26);
    final formats = MaterialLocalizations.of(
      tester.element(find.byType(DatePickerDialog)),
    );
    final written = [
      formats.formatFullDate(limit),
      formats.formatMediumDate(limit),
      formats.formatShortDate(limit),
      formats.formatCompactDate(limit),
      formats.formatShortMonthDay(limit),
      '26/12/2008',
      '26 12 2008',
    ];
    for (final date in written) {
      expect(find.textContaining(date), findsNothing);
    }
    final spoken = find.semantics
        .byPredicate((node) => written.any(node.label.contains))
        .evaluate();
    expect(spoken, hasLength(inTheMonth));
    for (final node in spoken) {
      expect(node.label, '26, ${formats.formatFullDate(limit)}');
      expect(node, isNot(isSemantics(isSelected: true)));
    }
  }

  test('the consent text is the one the owner approved, in this order', () {
    final texts = jsonDecode(
      File('lib/core/l10n/app_en.arb').readAsStringSync(),
    ) as Map<String, dynamic>;
    expect(
      [
        for (final MapEntry(:key, :value) in texts.entries)
          if (key.startsWith('tasteConsent') && !key.endsWith('Missing')) value,
      ].join('\n'),
      '''
Before you start
Memes is for adults (18+). You sort memes, and Relay uses your answers to find people who laugh at the same things.
What is stored:
the nickname, city, language and intent you enter, up to three humour tags, and your answer to each meme. Your messages are never read for this.
Your age:
you enter your birth date on this phone. It is not sent or stored. Only "18 or older: yes or no" and the date of that answer are.
Who sees it:
nobody sees your answers one by one. Someone you are introduced to sees your nickname and up to three memes you both liked. Your username is shown only if you both say yes.
This is a test:
some introductions are made at random, to check whether matching by taste really works. You are not told which ones.
Pause or leave at any time:
leaving hides you at once and deletes your Memes data. If someone has an open introduction to you, they keep the card with your nickname and shared memes until it closes, at most six days. Backups are overwritten after 35 days. Your normal chats stay.
I have read this and agree that Relay stores and uses my answers for Memes.
Introduce me to other people.
You can sort memes without this, and change it at any time.''',
    );
  });

  testWidgets('from the explanation to a member', (tester) async {
    await open(tester);
    await tapText(tester, 'Continue');
    expect(find.text('Tick this box to go on.'), findsOneWidget);
    expect(_birthDate, findsNothing);
    await enterAge(tester, '31 02 1990');
    expect(find.textContaining('Enter a real date'), findsOneWidget);
    await typeInto(tester, 'birth-date', '24 03 1990');
    await tapText(tester, 'Continue');

    await tapJoin(tester);
    expect(find.text('Fill this in to go on.'), findsNWidgets(2));
    expect(area.called('join'), isEmpty);
    await fillIn(tester);
    await tapText(tester, 'Friendship');
    for (final tag in ['Dry', 'Absurd', 'Puns', 'Niche']) {
      await tapText(tester, tag);
    }
    await tapJoin(tester);
    expect(app.location, TasteRoutes.hub);
    expect(find.text('Swipe on cards'), findsOneWidget);
    final joined = area.joined!;
    expect((joined.after, joined.adult), ('m-0', true));
    expect(joined.introductions, isFalse, reason: 'off by default');
    final profile = joined.profile!;
    expect((profile.nickname, profile.city), ('Kiwi', 'Pune'));
    expect(profile.language, 'en', reason: 'nobody is asked');
    expect(profile.intent, TasteIntent.friendship);
    expect(profile.humourTags, [
      HumourTag.dry,
      HumourTag.absurd,
      HumourTag.puns,
    ]);
  });

  testWidgets('introductions are a choice of their own', (tester) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    await tapText(tester, 'Introduce me to other people.');
    await tapJoin(tester);
    expect(area.joined!.introductions, isTrue);
  });

  testWidgets('18 today joins', (tester) async {
    await open(tester);
    await enterAge(tester, '26 12 2008');
    expect(find.text('About you'), findsOneWidget);
    expect(area.called('join'), isEmpty);
  });

  testWidgets('18 tomorrow: asked once whether the date is right, then no', (
    tester,
  ) async {
    await open(tester);
    await enterAge(tester, '27 12 2008');
    expect(find.text('Is this date right?'), findsOneWidget);
    expect(find.textContaining(RegExp('18|adult|old')), findsNothing);
    await tapText(tester, 'Change it');
    expect(_birthDate, findsOneWidget);
    expect(area.called('join'), isEmpty);
    await tapText(tester, 'Continue');
    await tapText(tester, 'It is right');
    expect(app.location, TasteRoutes.hub);
    expect(find.textContaining('not available to you'), findsOneWidget);
    expect(area.joined!.adult, isFalse);
    expect(area.joined!.profile, isNull);
    expect(find.text('See how it works'), findsNothing);
  });

  testWidgets('without a network a no stays a no', (tester) async {
    await open(tester);
    area.failures['join'] = const RelayFailure(RelayErrorCode.network);
    await enterAge(tester, '01 01 2015');
    await tapText(tester, 'It is right');
    expect(find.text('Retry'), findsOneWidget);
    app.router.goNamed(TasteRoutes.joinName);
    await tester.pumpAndSettle();
    expect(find.text('Before you start'), findsNothing);
    area.failures.clear();
    await tapText(tester, 'Retry');
    expect(find.textContaining('not available to you'), findsOneWidget);
  });

  testWidgets('a no that was not sent stays one after going away', (
    tester,
  ) async {
    await open(tester);
    area.failures['join'] = const RelayFailure(RelayErrorCode.network);
    await enterAge(tester, '01 01 2015');
    await tapText(tester, 'It is right');
    await app.goAway(tester);
    await app.comeBack(tester);
    expect(find.text('Retry'), findsOneWidget);
    expect(find.text('See how it works'), findsNothing);
    await app.goAway(tester);
    area.failures.clear();
    await app.comeBack(tester, name: TasteRoutes.joinName);
    expect(find.textContaining('not available to you'), findsOneWidget);
    expect(find.text('Before you start'), findsNothing);
    expect(area.called('join'), hasLength(3), reason: 'sent by itself');
    expect(area.joined!.adult, isFalse);
  });

  testWidgets('a join goes on while the person is away', (tester) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    final gate = area.gates['join'] = Completer<void>();
    await tester.tap(find.widgetWithText(RelayButton, 'Join'));
    await tester.pump();
    await app.goAway(tester);
    await app.comeBack(tester, name: TasteRoutes.joinName, settle: false);
    final button = tester.widget<RelayButton>(find.byType(RelayButton));
    expect(button.loading, isTrue);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Swipe on cards'), findsOneWidget);
    expect(area.called('join'), hasLength(1));
  });

  testWidgets('Back goes one step back; the birth date is gone', (
    tester,
  ) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Before you start'), findsOneWidget);
    await tapText(tester, 'Continue');
    expect(_birthDate, findsNothing, reason: 'a known age is not asked again');
    expect(find.text('Pune'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(app.location, TasteRoutes.hub);
  });

  testWidgets('the birth date field has no restoration', (tester) async {
    await open(tester);
    await agree(tester);
    final field = tester.widget<TextField>(
      find.descendant(of: _birthDate, matching: find.byType(TextField)),
    );
    expect(field.restorationId, isNull);
    expect(field.autofillHints, isNull);
  });

  testWidgets('a double tap joins once, a failure keeps what was typed', (
    tester,
  ) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    final gate = area.gates['join'] = Completer<void>();
    area.failures['join'] = const RelayFailure(RelayErrorCode.network);
    final button = find.widgetWithText(RelayButton, 'Join');
    await tester.tap(button);
    await tester.tap(button);
    await tester.pump();
    await tester.tap(find.byType(RelayButton), warnIfMissed: false);
    gate.complete();
    await tester.pumpAndSettle();
    expect(area.called('join'), hasLength(1));
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    expect(find.text('Pune'), findsOneWidget);
  });

  testWidgets('the answer shows as what it is', (tester) async {
    for (final (answer, text) in [
      (const TasteUnavailable() as TasteAccess, 'not open right now'),
      (tasteMember(id: 'm-other', paused: true), 'You are paused'),
      (const TasteRefused(), 'not available to you'),
    ]) {
      await tester.pumpWidget(const SizedBox());
      await open(tester);
      area.joinAnswer = answer;
      await enterAge(tester, '24 03 1990');
      await fillIn(tester);
      await tapJoin(tester);
      expect(app.location, TasteRoutes.hub);
      expect(find.textContaining(text), findsOneWidget);
    }
  });

  testWidgets('a stale join says so and keeps what was typed', (tester) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    area
      ..failures['join'] = const RelayFailure(RelayErrorCode.stale)
      ..current = const TasteNewcomer(newest: 'm-7');
    await tapJoin(tester);
    expect(app.location, '${TasteRoutes.hub}/${TasteRoutes.joinSegment}');
    expect(find.textContaining('changed in the meantime'), findsOneWidget);
    expect(find.text(' Kiwi '), findsOneWidget);
    expect(find.text('Pune'), findsOneWidget);
    area.failures.clear();
    // The message goes from the button.
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    await tapJoin(tester);
    expect(area.joined!.after, 'm-7');
    expect(app.location, TasteRoutes.hub);
  });

  testWidgets('leaving while joining: the late answer moves nobody', (
    tester,
  ) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    final gate = area.gates['join'] = Completer<void>();
    area.failures['join'] = const RelayFailure(RelayErrorCode.network);
    await tester.tap(find.widgetWithText(RelayButton, 'Join'));
    await tester.pump();
    app.router.goNamed(TasteRoutes.hubName);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);
    expect(find.text('See how it works'), findsOneWidget);
  });

  testWidgets('another account starts from the first step', (tester) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    await fillIn(tester);
    app.changeAccount(FakeTasteRepository(const TasteNewcomer()));
    await tester.pumpAndSettle();
    expect(find.text('Before you start'), findsOneWidget);
    expect(find.text('Pune'), findsNothing);
    expect(
      tester.widget<CheckboxListTile>(find.byType(CheckboxListTile)).value,
      isFalse,
    );
  });

  testWidgets('a confirmation of the old account refuses nobody', (
    tester,
  ) async {
    await open(tester);
    await enterAge(tester, '01 01 2015');
    final next = FakeTasteRepository(const TasteNewcomer());
    app.changeAccount(next);
    await tester.pumpAndSettle();
    await tapText(tester, 'It is right');
    expect(next.called('join'), isEmpty);
    expect(area.called('join'), isEmpty);
    expect(find.text('Before you start'), findsOneWidget);
  });
  testWidgets(
    'calendar starts with years, cancel keeps typing, and a choice fills the field',
    (tester) async {
      final semantics = tester.ensureSemantics();
      await open(tester);
      await agree(tester);
      await typeInto(tester, 'birth-date', '24 03 1990');
      final calendar = find.widgetWithText(
        RelayButton,
        'Choose in the calendar',
      );
      expect(tester.getSize(calendar).shortestSide, greaterThanOrEqualTo(48));
      await tester.tap(calendar);
      await tester.pumpAndSettle();
      expect(find.byType(YearPicker), findsOneWidget);
      expectNoLimit(tester, inTheMonth: 0);
      // Not even in the year in which somebody turns 18.
      await tester.scrollUntilVisible(
        find.text('2008'),
        -50,
        scrollable: find.descendant(
          of: find.byType(YearPicker),
          matching: find.byType(Scrollable),
        ),
      );
      await tapText(tester, '2008');
      expect(find.text('December 2008'), findsOneWidget);
      expectNoLimit(tester, inTheMonth: 1);
      await tapText(tester, 'Cancel');
      expect(find.text('24 03 1990'), findsOneWidget);
      await tester.tap(calendar);
      await tester.pumpAndSettle();
      await tapText(tester, '2026');
      await tapText(tester, '1');
      await tapText(tester, 'OK');
      expect(find.text('01 12 2026'), findsOneWidget);
      semantics.dispose();
    },
  );

  testWidgets('introductions off is explained and remains optional', (
    tester,
  ) async {
    await open(tester);
    await enterAge(tester, '24 03 1990');
    expect(
      find.text('Off: you can sort memes, but you will not meet anybody.'),
      findsOneWidget,
    );
    await tapText(tester, 'Introduce me to other people.');
    expect(
      find.text('Off: you can sort memes, but you will not meet anybody.'),
      findsNothing,
    );
    await tapText(tester, 'Introduce me to other people.');
    await fillIn(tester);
    await tapJoin(tester);
    expect(area.joined!.introductions, isFalse);
  });
}
