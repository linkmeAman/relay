import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_parts.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_sheet.dart';

import '../../../../core/ui/goldens/golden_harness.dart';
import '../../../../support/fireside_fakes.dart';
import '../../../../support/pump.dart';

Widget _opener({
  String conversationId = 'c-1',
  String? peerName = '@mika',
  bool canAnswer = true,
}) => Scaffold(
  body: Builder(
    builder: (context) => TextButton(
      onPressed: () => unawaited(
        RelaySheet.show<void>(
          context,
          title: AppLocalizations.of(context).firesideTitle,
          draggable: false,
          child: FiresideSheet(
            conversationId: conversationId,
            peerName: peerName,
            canAnswer: canAnswer,
          ),
        ),
      ),
      child: const Text('open'),
    ),
  ),
);

Future<void> _openSheet(
  WidgetTester tester, {
  required FakeFiresideRepository repository,
  DateTime Function()? clock,
  String? peerName = '@mika',
  bool canAnswer = true,
  Size size = const Size(392, 800),
  TextScaler textScaler = TextScaler.noScaling,
  TextDirection direction = TextDirection.ltr,
  bool loading = false,
}) async {
  tester.view
    ..physicalSize = size
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    relayTestApp(
      _opener(peerName: peerName, canAnswer: canAnswer),
      overrides: firesideOverrides(
        repository,
        clock: clock ?? () => firesideDay,
      ),
      textScaler: textScaler,
      direction: direction,
    ),
  );
  await tester.pumpAndSettle();
  await tester.tap(find.text('open'));
  if (loading) {
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
  } else {
    await tester.pumpAndSettle();
  }
}

String _everything(WidgetTester tester) {
  final words = StringBuffer();
  for (final text in tester.widgetList<Text>(find.byType(Text))) {
    words.writeln('${text.data}|${text.semanticsLabel}');
  }
  void visit(SemanticsNode node) {
    words.writeln('${node.label}|${node.value}|${node.hint}|${node.tooltip}');
    node.visitChildren((child) {
      visit(child);
      return true;
    });
  }

  visit(tester.getSemantics(find.byType(MaterialApp)));
  return '$words';
}

/// The live regions of the page: what a screen reader speaks by itself.
Map<int, String> _liveRegions(WidgetTester tester) {
  final found = <int, String>{};
  void visit(SemanticsNode node) {
    final data = node.getSemanticsData();
    if (data.flagsCollection.isLiveRegion) found[node.id] = data.label;
    node.visitChildren((child) {
      visit(child);
      return true;
    });
  }

  visit(tester.getSemantics(find.byType(MaterialApp)));
  return found;
}

/// Lays a dialog over [below]: the page under it stays visible.
Future<NavigatorState> _cover(WidgetTester tester, Finder below) async {
  final context = tester.element(below);
  unawaited(
    showDialog<void>(context: context, builder: (_) => const Text('top')),
  );
  await tester.pumpAndSettle();
  return Navigator.of(context, rootNavigator: true);
}

void main() {
  setUpAll(loadGoldenFonts);

  testWidgets('unanswered sheet sends choice on tap and closes', (
    tester,
  ) async {
    final repo = FakeFiresideRepository();
    await _openSheet(tester, repository: repo);

    expect(find.text('Fireside question'), findsOneWidget);
    expect(find.text('Mountains or sea?'), findsOneWidget);
    await tester.tap(find.text('Sea'));
    await tester.pumpAndSettle();

    expect(repo.answerCalls, hasLength(1));
    expect(repo.answerCalls.single.choice, FiresidePick.second);
    expect(find.byType(FiresideSheet), findsNothing);
  });

  testWidgets(
    'double tap sends once and error shows banner and keeps buttons',
    (tester) async {
      final repo = FakeFiresideRepository();
      final gate = repo.answerGate = Completer<void>();
      await _openSheet(tester, repository: repo);

      await tester.tap(find.text('Mountains'));
      await tester.pump();
      for (final button in tester.widgetList<RelayButton>(
        find.byType(RelayButton),
      )) {
        expect(button.onPressed, isNull);
      }
      await tester.tap(find.text('Sea'), warnIfMissed: false);
      await tester.pump();
      gate.complete();
      await tester.pumpAndSettle();
      expect(repo.answerCalls, hasLength(1));

      // Reopen with error.
      repo.stored.clear();
      repo.answerFailure = const RelayFailure(RelayErrorCode.network);
      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Mountains'));
      await tester.pumpAndSettle();
      expect(find.byType(FiresideSheet), findsOneWidget);
      expect(find.byType(RelayBanner), findsOneWidget);
      expect(
        find.text(
          'Cannot reach the server. Check the address and your connection.',
        ),
        findsOneWidget,
      );
      for (final button in tester.widgetList<RelayButton>(
        find.byType(RelayButton),
      )) {
        expect(button.onPressed, isNotNull);
      }
    },
  );

  testWidgets('retry after read failure really reads again', (tester) async {
    final repo = FakeFiresideRepository()
      ..answersFailure = const RelayFailure(RelayErrorCode.network);
    await _openSheet(tester, repository: repo);

    expect(find.byType(RelayBanner), findsOneWidget);
    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(repo.answersCalls, 1);

    // First retry fails again, second retry succeeds.
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(repo.answersCalls, 2);
    expect(find.byType(RelayBanner), findsOneWidget);

    repo.answersFailure = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(repo.answersCalls, 3);
    expect(find.byType(RelayBanner), findsNothing);
    expect(find.widgetWithText(RelayButton, 'Mountains'), findsOneWidget);
    expect(find.widgetWithText(RelayButton, 'Sea'), findsOneWidget);
  });

  testWidgets('peer choice stays private before my answer', (tester) async {
    final handle = tester.ensureSemantics();
    for (final state in ['loaded', 'loading', 'error']) {
      final trees = <String>[];
      for (final choice in FiresidePick.values) {
        final repo = FakeFiresideRepository()
          ..setAnswers('c-1', firesideTodayId, theirs: choice)
          ..silent = state == 'loading';
        if (state == 'error') {
          repo.answersFailure = const RelayFailure(RelayErrorCode.network);
        }
        await _openSheet(tester, repository: repo, loading: state == 'loading');
        for (final text in tester.widgetList<Text>(find.byType(Text))) {
          for (final value in [text.data, text.semanticsLabel]) {
            if (value != null &&
                RegExp('mountains|sea', caseSensitive: false).hasMatch(value)) {
              expect(value, isIn(['Mountains or sea?', 'Mountains', 'Sea']));
            }
          }
        }
        trees.add(_everything(tester));
        expect(trees.last.toLowerCase(), isNot(contains('chose')));
        await tester.pumpWidget(const SizedBox());
      }
      expect(trees[0], trees[1], reason: state);
    }
    handle.dispose();
  });

  testWidgets('announces result once after answer and not on opening', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    // Opening an already-answered sheet produces no live region.
    final answeredRepo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, mine: FiresidePick.second);
    await _openSheet(tester, repository: answeredRepo);
    expect(find.text('You chose sea.'), findsOneWidget);
    expect(_liveRegions(tester), isEmpty);
    await tester.pumpWidget(const SizedBox());

    // Tapping a choice that was already answered on another device leaves the
    // sheet open on "You chose …" and announces it once.
    final repo = FakeFiresideRepository();
    final gate = repo.answerGate = Completer<void>();
    await _openSheet(tester, repository: repo);
    expect(_liveRegions(tester), isEmpty);

    await tester.tap(find.text('Mountains'));
    await tester.pump();
    repo.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
      mine: FiresidePick.first,
    );
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('You chose mountains.'), findsOneWidget);
    final announced = _liveRegions(tester);
    expect(announced.values, ['You chose mountains.']);

    // Unrelated rebuild keeps the same live region without re-announcing.
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), announced);
    handle.dispose();
  });

  testWidgets('a result that came under a dialog is spoken once on return', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repo = FakeFiresideRepository();
    await _openSheet(tester, repository: repo);

    var navigator = await _cover(tester, find.byType(FiresideSheet));
    repo.setAnswers('c-1', firesideTodayId, mine: FiresidePick.first);
    await tester.pumpAndSettle();
    expect(find.text('You chose mountains.'), findsOneWidget);
    expect(_liveRegions(tester), isEmpty);

    navigator.pop();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester).values, ['You chose mountains.']);

    navigator = await _cover(tester, find.byType(FiresideSheet));
    navigator.pop();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), isEmpty);
    handle.dispose();
  });

  testWidgets('a failed refresh before the answer keeps the result spoken', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repo = FakeFiresideRepository();
    await _openSheet(tester, repository: repo);
    repo.answersFailure = const RelayFailure(RelayErrorCode.network);
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(find.byType(RelayButton), findsNWidgets(2));

    repo.answersFailure = null;
    repo.setAnswers('c-1', firesideTodayId, mine: FiresidePick.first);
    await tester.pumpAndSettle();
    expect(_liveRegions(tester).values, ['You chose mountains.']);
    handle.dispose();
  });

  testWidgets('already answered shows card lines and tomorrow note', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, mine: FiresidePick.second);
    await _openSheet(tester, repository: repo);

    expect(find.text('You chose sea.'), findsOneWidget);
    expect(find.text('Tomorrow there is a new one.'), findsOneWidget);
    expect(find.byType(RelayButton), findsNothing);

    // When both answered, shows the two comparison rows + tomorrow note.
    repo.setAnswers(
      'c-1',
      firesideTodayId,
      mine: FiresidePick.second,
      theirs: FiresidePick.second,
    );
    await tester.pumpAndSettle();
    expect(find.text('You'), findsOneWidget);
    expect(find.text('@mika'), findsOneWidget);
    expect(find.text('You both chose sea!'), findsOneWidget);
    expect(find.text('Tomorrow there is a new one.'), findsOneWidget);
  });

  testWidgets('unanswered choices survive a refresh error and can be sent', (
    tester,
  ) async {
    final repo = FakeFiresideRepository();
    await _openSheet(tester, repository: repo);
    expect(find.byType(RelayButton), findsNWidgets(2));

    repo.answersFailure = const RelayFailure(RelayErrorCode.network);
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(repo.answersCalls, 2);
    expect(find.byType(RelayBanner), findsNothing);
    for (final label in ['Mountains', 'Sea']) {
      final button = tester.widget<RelayButton>(
        find.widgetWithText(RelayButton, label),
      );
      expect(button.onPressed, isNotNull);
    }

    repo.answersFailure = null;
    await tester.tap(find.text('Sea'));
    await tester.pumpAndSettle();
    expect(repo.answerCalls, hasLength(1));
    expect(repo.answerCalls.single.choice, FiresidePick.second);
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
    expect(find.text('You chose sea.'), findsOneWidget);
  });

  testWidgets('known comparison survives refresh error with neutral name', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers(
        'c-1',
        firesideTodayId,
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      );
    await _openSheet(tester, repository: repo, peerName: null);
    expect(find.text('The other person'), findsOneWidget);
    expect(find.text('Deleted user'), findsNothing);
    repo.answersFailure = const RelayFailure(RelayErrorCode.network);
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(find.byType(FiresideComparison), findsOneWidget);
    expect(find.byType(RelayBanner), findsNothing);
  });

  testWidgets('send error clears when an answer arrives or the day changes', (
    tester,
  ) async {
    var now = DateTime(2026, 12, 31, 23, 59, 30);
    final repo = FakeFiresideRepository()
      ..answerFailure = const RelayFailure(RelayErrorCode.network);
    await _openSheet(tester, repository: repo, clock: () => now);
    await tester.tap(find.text('Sea'));
    await tester.pumpAndSettle();
    expect(find.byType(RelayBanner), findsOneWidget);
    repo.setAnswers('c-1', firesideTodayId, mine: FiresidePick.first);
    await tester.pumpAndSettle();
    expect(find.text('You chose mountains.'), findsOneWidget);
    expect(find.byType(RelayBanner), findsNothing);

    repo.setAnswers('c-1', firesideTodayId);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sea'));
    await tester.pumpAndSettle();
    expect(find.byType(RelayBanner), findsOneWidget);
    now = DateTime(2027, 1, 1, 0, 0, 5);
    await tester.pump(const Duration(seconds: 35));
    await tester.pumpAndSettle();
    expect(find.text('Early morning or late night?'), findsOneWidget);
    expect(find.byType(RelayBanner), findsNothing);
  });

  testWidgets('midnight in the sheet switches to the next day question', (
    tester,
  ) async {
    var now = DateTime(2026, 12, 31, 23, 59, 30);
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', '2026-12-31', mine: FiresidePick.second);
    await _openSheet(tester, repository: repo, clock: () => now);

    expect(find.text('Mountains or sea?'), findsOneWidget);
    expect(find.text('Tomorrow there is a new one.'), findsOneWidget);

    now = DateTime(2027, 1, 1, 0, 0, 5);
    await tester.pump(const Duration(seconds: 35));
    await tester.pumpAndSettle();

    expect(find.text('Early morning or late night?'), findsOneWidget);
    expect(find.text('Early morning'), findsOneWidget);
    expect(find.text('Late night'), findsOneWidget);
    expect(find.text('Tomorrow there is a new one.'), findsNothing);
  });

  testWidgets('late send results do not change the next day sheet', (
    tester,
  ) async {
    for (final cannotShare in [false, true]) {
      var now = DateTime(2026, 12, 31, 23, 59, 30);
      final repo = FakeFiresideRepository()..cannotShare = cannotShare;
      final gate = repo.answerGate = Completer<void>();
      await _openSheet(tester, repository: repo, clock: () => now);
      await tester.tap(find.text('Sea'));
      await tester.pump();
      now = DateTime(2027, 1, 1, 0, 0, 5);
      await tester.pump(const Duration(seconds: 35));
      await tester.pumpAndSettle();
      gate.complete();
      await tester.pumpAndSettle();

      expect(find.byType(FiresideSheet), findsOneWidget);
      expect(find.text('Early morning or late night?'), findsOneWidget);
      for (final label in ['Early morning', 'Late night']) {
        final button = tester.widget<RelayButton>(
          find.widgetWithText(RelayButton, label),
        );
        expect(button.onPressed, isNotNull);
      }
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('sheet fits 320 wide at 200% text and meets 48 dp targets', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repo = FakeFiresideRepository()
      ..questions['2026-12-31'] = const FiresideQuestion(
        first: 'fresh coffee smell',
        second: 'peanut butter',
      );
    await _openSheet(
      tester,
      repository: repo,
      size: const Size(320, 568),
      textScaler: doubleTextScaler,
      direction: TextDirection.rtl,
    );
    expect(tester.takeException(), isNull);
    for (final label in ['Fresh coffee smell', 'Peanut butter']) {
      final button = find.widgetWithText(RelayButton, label);
      expect(tester.getSize(button).height, greaterThanOrEqualTo(48));
      final paragraph = tester.renderObject<RenderParagraph>(find.text(label));
      for (final match in RegExp(r'\S+').allMatches(label)) {
        final boxes = paragraph.getBoxesForSelection(
          TextSelection(baseOffset: match.start, extentOffset: match.end),
        );
        expect(boxes, hasLength(1));
        expect(boxes.single.right, lessThanOrEqualTo(paragraph.size.width));
      }
    }
    await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
    handle.dispose();
  });
}
