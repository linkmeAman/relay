import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/introduction_watch.dart';

import '../../../../support/taste_app.dart';

const _network = RelayFailure(RelayErrorCode.network);
const _every = IntroductionWatch.every;

/// The time is the one of the test, so nothing here waits for real.
void main() {
  setUpAll(initializeDateFormatting);

  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, {
    String name = TasteRoutes.hubName,
    TasteAccess? access,
  }) async {
    area = FakeTasteRepository(access ?? tasteMember(), cards: 40)
      ..answerCards(23)
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    app = TasteApp(area);
    await app.pump(tester, name: name);
    area.calls.clear();
  }

  int reads() => area.called('introduction').length;

  void state(WidgetTester tester, List<AppLifecycleState> states) {
    for (final state in states) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
  }

  for (final (name, before, after) in [
    (TasteRoutes.hubName, 'We are looking for somebody', 'We found somebody'),
    (TasteRoutes.deckName, 'I like it', 'We found somebody'),
    (TasteRoutes.introductionName, 'Nobody right now', 'You both like'),
  ]) {
    testWidgets('$name: somebody who was found turns up by itself, with one '
        'read each time', (tester) async {
      await open(tester, name: name);
      expect(find.text(before), findsOneWidget);
      await tester.pump(_every - const Duration(seconds: 1));
      expect(reads(), 0);
      await tester.pump(const Duration(seconds: 1));
      expect(area.calls, ['introduction'], reason: 'and nothing else');
      expect(find.text(after), findsNothing);
      area.introductionState = (
        introduction: tasteIntroduction(),
        reason: null,
      );
      await tester.pump(_every);
      await tester.pumpAndSettle();
      expect(reads(), 2);
      expect(find.text(after), findsOneWidget);
    });
  }

  testWidgets('the first who said yes sees the match by itself', (
    tester,
  ) async {
    await open(tester);
    area.introductionState = (
      introduction: tasteIntroduction(
        reply: IntroductionReply.interested,
        conversationId: 'c-9',
      ),
      reason: null,
    );
    await tester.pump(_every);
    await tester.pumpAndSettle();
    expect(find.text('You and Mango both said yes'), findsOneWidget);
  });

  testWidgets('failures change nothing and make it wait longer, up to two '
      'minutes', (tester) async {
    await open(tester);
    area.failures['introduction'] = _network;
    for (final (i, wait) in [15, 30, 60, 120, 120].indexed) {
      await tester.pump(Duration(seconds: wait - 1));
      expect(reads(), i, reason: 'not before $wait seconds');
      await tester.pump(const Duration(seconds: 1));
      await tester.pump();
      expect(reads(), i + 1, reason: 'after $wait seconds');
      expect(find.text('We are looking for somebody'), findsOneWidget);
      expect(find.byType(SnackBar), findsNothing);
    }
    expect(area.called('access'), isEmpty);
    area.failures.clear();
    await tester.pump(const Duration(minutes: 2));
    await tester.pump();
    await tester.pump(_every);
    expect(reads(), 7, reason: 'back to the usual time');
  });

  testWidgets('a slow answer is waited for, not asked for again', (
    tester,
  ) async {
    await open(tester);
    final gate = area.gates['introduction'] = Completer<void>();
    await tester.pump(_every);
    await tester.pump(_every * 4);
    expect(reads(), 1);
    gate.complete();
    await tester.pump();
    await tester.pump(_every);
    expect(reads(), 2);
  });

  testWidgets('a refusal has the access read again, which closes the area', (
    tester,
  ) async {
    await open(tester);
    // What 403 matching_unavailable is to the app.
    area
      ..failures['introduction'] = const RelayFailure(RelayErrorCode.unknown)
      ..current = const TasteUnavailable();
    await tester.pump(_every);
    await tester.pumpAndSettle();
    expect(area.calls, ['introduction', 'access']);
    expect(find.textContaining('not open right now'), findsOneWidget);
    await tester.pump(const Duration(minutes: 5));
    expect(area.calls, hasLength(2), reason: 'no member, no reading');
  });

  testWidgets('nothing is read in the background; the time starts anew in '
      'front', (tester) async {
    await open(tester);
    state(tester, [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ]);
    await tester.pump(const Duration(minutes: 5));
    expect(reads(), 0);
    state(tester, [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]);
    await tester.pump(_every - const Duration(seconds: 1));
    expect(reads(), 0);
    await tester.pump(const Duration(seconds: 1));
    expect(reads(), 1);
  });

  testWidgets('only the page on top asks, and none after the area is left', (
    tester,
  ) async {
    await open(tester, name: TasteRoutes.deckName);
    await tester.pump(_every);
    await tester.pump();
    expect(reads(), 1, reason: 'not the first page below as well');
    app.router.goNamed(TasteRoutes.settingsName);
    await tester.pumpAndSettle();
    area.calls.clear();
    await tester.pump(const Duration(minutes: 5));
    expect(reads(), 0, reason: 'the settings show no introduction');
    await app.goAway(tester);
    await tester.pump(const Duration(minutes: 5));
    expect(area.calls, isEmpty);
  });

  testWidgets('somebody who is no member has nothing read', (tester) async {
    await open(tester, access: const TasteNewcomer());
    await tester.pump(const Duration(minutes: 5));
    expect(area.calls, isEmpty);
  });

  testWidgets('not while a reply runs', (tester) async {
    await open(tester);
    area.introductionState = (introduction: tasteIntroduction(), reason: null);
    app.router.goNamed(TasteRoutes.introductionName);
    await tester.pumpAndSettle();
    await tester.pump(_every);
    await tester.pumpAndSettle();
    area.calls.clear();
    final gate = area.gates['reply'] = Completer<void>();
    await tester.tap(find.text('Interested'));
    await tester.pump(_every * 3);
    expect(reads(), 0);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('You said yes'), findsOneWidget);
  });

  testWidgets('a report keeps its person, also when an answer comes while the '
      'reasons are open, and its page stays', (tester) async {
    await open(tester);
    area.introductionState = (introduction: tasteIntroduction(), reason: null);
    app.router.goNamed(TasteRoutes.introductionName);
    await tester.pumpAndSettle();
    await tester.pump(_every);
    await tester.pumpAndSettle();
    area
      ..calls.clear()
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    final gate = area.gates['introduction'] = Completer<void>();
    await tester.pump(_every);
    expect(reads(), 1, reason: 'on its way when the sheet opens');
    await tapText(tester, 'Report this person');
    gate.complete();
    await tester.pump(const Duration(minutes: 5));
    expect(reads(), 1, reason: 'none more under the sheet');
    await tapText(tester, 'Threats');
    await tapText(tester, 'Continue');
    await tester.pump(const Duration(minutes: 5));
    await tapText(tester, 'Report and block');
    expect(area.called('report'), ['report i-1 threat']);
    await tester.pump(const Duration(minutes: 5));
    expect(find.text('Report sent'), findsOneWidget);
    expect(reads(), 1);
  });
}
