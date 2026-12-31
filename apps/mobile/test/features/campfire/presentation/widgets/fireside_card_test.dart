import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_card.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_parts.dart';

import '../../../../core/ui/goldens/golden_harness.dart';
import '../../../../support/fireside_fakes.dart';
import '../../../../support/pump.dart';

Future<void> _pump(
  WidgetTester tester, {
  required FakeFiresideRepository repository,
  String conversationId = 'c-1',
  String day = firesideTodayId,
  FiresidePick choice = FiresidePick.second,
  bool senderIsMe = false,
  String? peerName = '@mika',
  bool canAnswer = true,
  double width = 320,
  TextScaler textScaler = TextScaler.noScaling,
  TextDirection direction = TextDirection.ltr,
  RelayLook look = RelayLook.fresh,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      Scaffold(
        body: SingleChildScrollView(
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: width,
              child: FiresideCard(
                conversationId: conversationId,
                day: day,
                choice: choice,
                senderIsMe: senderIsMe,
                peerName: peerName,
                canAnswer: canAnswer,
              ),
            ),
          ),
        ),
      ),
      overrides: firesideOverrides(repository),
      textScaler: textScaler,
      direction: direction,
      theme: AppTheme.forLook(look),
    ),
  );
  await tester.pumpAndSettle();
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

List<String> _cutTexts(WidgetTester tester, TextDirection direction) => [
  for (final element in find.byType(RichText).evaluate())
    if (element.widget case final RichText text
        when text.text.style?.fontFamily != 'MaterialIcons')
      if (_isCut(text, element.renderObject! as RenderBox, direction))
        text.text.toPlainText(),
];

bool _isCut(RichText text, RenderBox box, TextDirection direction) {
  final paragraph = box as RenderParagraph;
  final plain = text.text.toPlainText();
  final hasLongToken = plain
      .split(RegExp(r'\s+'))
      .any((word) => word.length > 20);
  final painter = TextPainter(
    text: text.text,
    textDirection: direction,
    textScaler: text.textScaler,
    maxLines: text.maxLines,
  )..layout(maxWidth: box.size.width + 0.5);
  final clipped = RegExp(r'\S+').allMatches(plain).any((match) {
    final boxes = paragraph.getBoxesForSelection(
      TextSelection(baseOffset: match.start, extentOffset: match.end),
    );
    if (match.group(0)!.length <= 20 && _spansMultipleLines(boxes)) return true;
    return boxes.any(
      (rect) =>
          rect.left < -0.5 ||
          rect.right > box.size.width + 0.5 ||
          rect.bottom > box.size.height + 0.5,
    );
  });
  final cut =
      painter.didExceedMaxLines ||
      clipped ||
      (!hasLongToken && painter.minIntrinsicWidth > box.size.width + 0.5);
  painter.dispose();
  return cut;
}

bool _spansMultipleLines(List<TextBox> boxes) {
  if (boxes.length <= 1) return false;
  final minBottom = boxes.map((box) => box.bottom).reduce(math.min);
  final maxTop = boxes.map((box) => box.top).reduce(math.max);
  return maxTop >= minBottom - 1;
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

  testWidgets('every state of the card renders its copy', (tester) async {
    // 1. Theirs and I haven't answered (today).
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    await _pump(tester, repository: repo);
    expect(find.text('Fireside question'), findsOneWidget);
    expect(find.text('Mountains or sea?'), findsOneWidget);
    expect(find.text('@mika answered. And you?'), findsOneWidget);
    final mountainsRect = tester.getRect(
      find.widgetWithText(RelayButton, 'Mountains'),
    );
    final seaRect = tester.getRect(find.widgetWithText(RelayButton, 'Sea'));
    expect(mountainsRect.size, seaRect.size);
    expect(mountainsRect.top, seaRect.top);

    // 2. Mine and nothing from the other.
    repo.setAnswers('c-1', firesideTodayId, mine: FiresidePick.second);
    await _pump(tester, repository: repo, senderIsMe: true);
    expect(find.text('You chose sea.'), findsOneWidget);
    expect(find.byType(RelayButton), findsNothing);

    // 3. Both answered the same option (earlier day shows date).
    repo.setAnswers(
      'c-1',
      '2026-12-30',
      mine: FiresidePick.first,
      theirs: FiresidePick.first,
    );
    await _pump(
      tester,
      repository: repo,
      day: '2026-12-30',
      choice: FiresidePick.first,
      senderIsMe: false,
    );
    expect(find.text('Fireside question · December 30'), findsOneWidget);
    expect(find.text('Tea or coffee?'), findsOneWidget);
    expect(find.text('You'), findsOneWidget);
    expect(find.text('@mika'), findsOneWidget);
    expect(find.text('Tea'), findsNWidgets(2));
    expect(find.text('You both chose tea!'), findsOneWidget);

    // 4. Both answered different options: two rows and no match line.
    repo.setAnswers(
      'c-1',
      firesideTodayId,
      mine: FiresidePick.first,
      theirs: FiresidePick.second,
    );
    await _pump(
      tester,
      repository: repo,
      choice: FiresidePick.second,
      senderIsMe: false,
    );
    expect(find.text('You'), findsOneWidget);
    expect(find.text('Mountains'), findsOneWidget);
    expect(find.text('@mika'), findsOneWidget);
    expect(find.text('Sea'), findsOneWidget);
    expect(find.textContaining('both chose'), findsNothing);
  });

  testWidgets(
    'own card with both answers shows You chose and no FiresideComparison',
    (tester) async {
      final handle = tester.ensureSemantics();
      final repo = FakeFiresideRepository()
        ..setAnswers('c-1', firesideTodayId, mine: FiresidePick.first);
      await _pump(
        tester,
        repository: repo,
        choice: FiresidePick.first,
        senderIsMe: true,
      );
      expect(find.text('You chose mountains.'), findsOneWidget);
      expect(find.byType(FiresideComparison), findsNothing);
      expect(_liveRegions(tester), isEmpty);

      // Peer answers later: own card stays "You chose …" without comparison.
      repo.setAnswers(
        'c-1',
        firesideTodayId,
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      );
      await tester.pumpAndSettle();
      expect(find.text('You chose mountains.'), findsOneWidget);
      expect(find.byType(FiresideComparison), findsNothing);
      expect(find.text('@mika'), findsNothing);
      expect(_liveRegions(tester), isEmpty);

      // Also when both chose the same option.
      repo.setAnswers(
        'c-1',
        '2026-12-30',
        mine: FiresidePick.first,
        theirs: FiresidePick.first,
      );
      await _pump(
        tester,
        repository: repo,
        day: '2026-12-30',
        choice: FiresidePick.first,
        senderIsMe: true,
      );
      expect(find.text('You chose tea.'), findsOneWidget);
      expect(find.byType(FiresideComparison), findsNothing);
      expect(find.textContaining('both chose'), findsNothing);
      expect(_liveRegions(tester), isEmpty);
      handle.dispose();
    },
  );

  testWidgets(
    'hides the peer choice in widget and semantics tree before I answer',
    (tester) async {
      final handle = tester.ensureSemantics();
      for (final canAnswer in [true, false]) {
        final repoA = FakeFiresideRepository()
          ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.first);
        await _pump(
          tester,
          repository: repoA,
          choice: FiresidePick.first,
          canAnswer: canAnswer,
        );
        final treeA = _everything(tester);

        final repoB = FakeFiresideRepository()
          ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
        await _pump(
          tester,
          repository: repoB,
          choice: FiresidePick.second,
          canAnswer: canAnswer,
        );
        final treeB = _everything(tester);

        expect(treeA, treeB);
        expect(treeA, isNot(contains('chose')));
        expect(treeA, isNot(contains('both')));
      }

      // Also while loading.
      final loadingRepo = FakeFiresideRepository()..silent = true;
      await _pump(tester, repository: loadingRepo, choice: FiresidePick.first);
      final loadingA = _everything(tester);
      await _pump(tester, repository: loadingRepo, choice: FiresidePick.second);
      final loadingB = _everything(tester);
      expect(loadingA, loadingB);
      expect(loadingA, isNot(contains('chose')));

      // Also on read error.
      final errorRepoA = FakeFiresideRepository()
        ..answersFailure = const RelayFailure(RelayErrorCode.network);
      await _pump(tester, repository: errorRepoA, choice: FiresidePick.first);
      final errorA = _everything(tester);
      final errorRepoB = FakeFiresideRepository()
        ..answersFailure = const RelayFailure(RelayErrorCode.network);
      await _pump(tester, repository: errorRepoB, choice: FiresidePick.second);
      final errorB = _everything(tester);
      expect(errorA, errorB);
      expect(errorA, isNot(contains('chose')));
      handle.dispose();
    },
  );

  testWidgets('own card shows its answer without reading answers', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..answersFailure = const RelayFailure(RelayErrorCode.network);
    await _pump(tester, repository: repo, senderIsMe: true);
    expect(find.text('You chose sea.'), findsOneWidget);
    expect(find.byType(RelayBanner), findsNothing);
    expect(repo.answersCalls, 0);
  });

  testWidgets('received card retries an initial read error', (tester) async {
    final repo = FakeFiresideRepository()
      ..answersFailure = const RelayFailure(RelayErrorCode.network);
    await _pump(tester, repository: repo);
    expect(find.byType(RelayBanner), findsOneWidget);
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(repo.answersCalls, 2);
    expect(find.byType(RelayBanner), findsOneWidget);
    repo.answersFailure = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(repo.answersCalls, 3);
    expect(find.byType(RelayBanner), findsNothing);
    expect(find.widgetWithText(RelayButton, 'Sea'), findsOneWidget);
  });

  testWidgets('unanswered choices survive a refresh error and can be sent', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    await _pump(tester, repository: repo);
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
    expect(find.byType(FiresideComparison), findsOneWidget);
    expect(find.text('You both chose sea!'), findsOneWidget);
  });

  testWidgets('already answered on another device shows the first answer', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    final gate = repo.answerGate = Completer<void>();
    await _pump(tester, repository: repo);

    await tester.tap(find.text('Sea'));
    await tester.pump();
    repo.stored[('c-1', firesideTodayId)] = const FiresideAnswers(
      mine: FiresidePick.first,
      theirs: FiresidePick.second,
    );
    gate.complete();
    await tester.pumpAndSettle();

    expect(repo.answerCalls, hasLength(1));
    expect(repo.answerCalls.single.choice, FiresidePick.second);
    final comparison = tester.widget<FiresideComparison>(
      find.byType(FiresideComparison),
    );
    expect(comparison.mine, FiresidePick.first);
    expect(comparison.theirs, FiresidePick.second);
    expect(find.text('Mountains'), findsOneWidget);
    expect(find.text('Sea'), findsOneWidget);
    expect(find.text('You both chose sea!'), findsNothing);
  });

  testWidgets('known comparison survives refresh error and uses neutral name', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers(
        'c-1',
        firesideTodayId,
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      );
    await _pump(tester, repository: repo, peerName: null);
    expect(find.text('The other person'), findsOneWidget);
    expect(find.text('Deleted user'), findsNothing);
    repo.answersFailure = const RelayFailure(RelayErrorCode.network);
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(find.byType(FiresideComparison), findsOneWidget);
    expect(find.byType(RelayBanner), findsNothing);

    repo.answersFailure = null;
    await _pump(tester, repository: repo, peerName: 'Deleted user');
    expect(find.text('Deleted user'), findsOneWidget);
  });

  testWidgets('blocked card waits for answers before saying cannot answer', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()..answersGate = Completer<void>();
    repo.setAnswers(
      'c-1',
      firesideTodayId,
      mine: FiresidePick.first,
      theirs: FiresidePick.second,
    );
    await _pump(tester, repository: repo, canAnswer: false);
    expect(find.text("You can't answer in this chat any more."), findsNothing);
    repo.answersGate!.complete();
    await tester.pumpAndSettle();
    expect(find.byType(FiresideComparison), findsOneWidget);
  });

  testWidgets('choice buttons apply the measured horizontal padding', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    await _pump(tester, repository: repo);
    final button = tester.widget<FilledButton>(
      find.descendant(
        of: find.widgetWithText(RelayButton, 'Sea'),
        matching: find.byType(FilledButton),
      ),
    );
    final context = tester.element(find.byWidget(button));
    final padding = FilledButtonTheme.of(context).style!.padding!.resolve({})!;
    expect(padding.horizontal, 32);
  });

  testWidgets('announces comparison once after answer and not on opening', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    // Already answered on open: no live region.
    final openRepo = FakeFiresideRepository()
      ..setAnswers(
        'c-1',
        firesideTodayId,
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      );
    await _pump(tester, repository: openRepo);
    expect(find.text('You'), findsOneWidget);
    expect(_liveRegions(tester), isEmpty);

    // Own card on open: no live region.
    final ownRepo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, mine: FiresidePick.second);
    await _pump(tester, repository: ownRepo, senderIsMe: true);
    expect(find.text('You chose sea.'), findsOneWidget);
    expect(_liveRegions(tester), isEmpty);

    // Answering an unanswered card turns the comparison into a live region.
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    await _pump(tester, repository: repo);
    expect(_liveRegions(tester), isEmpty);

    await tester.tap(find.text('Mountains'));
    await tester.pumpAndSettle();
    final announced = _liveRegions(tester);
    expect(announced, hasLength(1));
    expect(announced.values.single, contains('You'));
    expect(announced.values.single, contains('Mountains'));
    expect(announced.values.single, contains('@mika'));
    expect(announced.values.single, contains('Sea'));

    // Unrelated refresh does not create a second announcement.
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), announced);

    // Covering the card and returning does not announce again.
    final navigator = Navigator.of(tester.element(find.byType(FiresideCard)));
    unawaited(
      navigator.push<void>(
        MaterialPageRoute<void>(
          builder: (_) => const Scaffold(body: Text('top')),
        ),
      ),
    );
    await tester.pumpAndSettle();
    navigator.pop();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), isEmpty);
    handle.dispose();
  });

  testWidgets('a result that came under a dialog is spoken once on return', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    await _pump(tester, repository: repo);

    var navigator = await _cover(tester, find.byType(FiresideCard));
    repo.setAnswers(
      'c-1',
      firesideTodayId,
      mine: FiresidePick.first,
      theirs: FiresidePick.second,
    );
    await tester.pumpAndSettle();
    expect(find.byType(FiresideComparison), findsOneWidget);
    expect(_liveRegions(tester), isEmpty);

    navigator.pop();
    await tester.pumpAndSettle();
    final announced = _liveRegions(tester);
    expect(announced, hasLength(1));
    expect(announced.values.single, contains('Mountains'));
    expect(announced.values.single, contains('Sea'));

    navigator = await _cover(tester, find.byType(FiresideCard));
    navigator.pop();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), isEmpty);
    handle.dispose();
  });

  testWidgets('a failed refresh before the answer keeps the result spoken', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    await _pump(tester, repository: repo);
    repo.answersFailure = const RelayFailure(RelayErrorCode.network);
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(find.byType(RelayButton), findsNWidgets(2));

    repo.answersFailure = null;
    repo.setAnswers(
      'c-1',
      firesideTodayId,
      mine: FiresidePick.first,
      theirs: FiresidePick.second,
    );
    await tester.pumpAndSettle();
    final announced = _liveRegions(tester);
    expect(announced, hasLength(1));
    expect(announced.values.single, contains('Mountains'));

    // A failed refresh after it says nothing again.
    repo.answersFailure = const RelayFailure(RelayErrorCode.network);
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), announced);
    repo.answersFailure = null;
    repo.notifyAll();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), announced);
    handle.dispose();
  });

  testWidgets('double tap sends once and disables both buttons while sending', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
    final gate = repo.answerGate = Completer<void>();
    await _pump(tester, repository: repo);

    await tester.tap(find.text('Mountains'));
    await tester.pump();
    // Both buttons are off while sending.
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
    expect(repo.answerCalls.single.choice, FiresidePick.first);
    expect(find.text('You'), findsOneWidget);
    expect(find.text('@mika'), findsOneWidget);
  });

  testWidgets('error shows usual message and brings buttons back', (
    tester,
  ) async {
    final repo = FakeFiresideRepository()
      ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second)
      ..answerFailure = const RelayFailure(RelayErrorCode.network);
    await _pump(tester, repository: repo);

    await tester.tap(find.text('Sea'));
    await tester.pumpAndSettle();

    expect(find.byType(SnackBar), findsOneWidget);
    for (final button in tester.widgetList<RelayButton>(
      find.byType(RelayButton),
    )) {
      expect(button.onPressed, isNotNull);
    }

    repo.answerFailure = null;
    await tester.tap(find.text('Sea'));
    await tester.pumpAndSettle();
    expect(find.text('You both chose sea!'), findsOneWidget);
  });

  for (final changeDay in [false, true]) {
    for (final fail in [false, true]) {
      testWidgets('ignores stale ${fail ? 'error' : 'cannotShare'} after '
          '${changeDay ? 'day' : 'conversation'} changes', (tester) async {
        final repo = FakeFiresideRepository()
          ..cannotShare = !fail
          ..answerFailure = fail
              ? const RelayFailure(RelayErrorCode.network)
              : null;
        final gate = repo.answerGate = Completer<void>();
        await _pump(tester, repository: repo);
        final cardState = tester.state(find.byType(FiresideCard));

        await tester.tap(find.text('Sea'));
        await tester.pump();
        expect(repo.answerCalls, hasLength(1));
        await _pump(
          tester,
          repository: repo,
          conversationId: changeDay ? 'c-1' : 'c-2',
          day: changeDay ? '2026-12-30' : firesideTodayId,
        );
        expect(tester.state(find.byType(FiresideCard)), same(cardState));

        gate.complete();
        await tester.pumpAndSettle();
        expect(find.byType(RelayButton), findsNWidgets(2));
        for (final button in tester.widgetList<RelayButton>(
          find.byType(RelayButton),
        )) {
          expect(button.onPressed, isNotNull);
        }
        expect(find.byType(SnackBar), findsNothing);
        expect(
          find.text("You can't answer in this chat any more."),
          findsNothing,
        );
      });
    }
  }

  testWidgets(
    'blocked or ended chat shows no buttons and cannotShare hides them',
    (tester) async {
      final repo = FakeFiresideRepository()
        ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
      await _pump(tester, repository: repo, canAnswer: false);
      expect(
        find.text("You can't answer in this chat any more."),
        findsOneWidget,
      );
      expect(find.byType(RelayButton), findsNothing);

      repo.cannotShare = true;
      await _pump(tester, repository: repo, canAnswer: true);
      await tester.tap(find.text('Sea'));
      await tester.pumpAndSettle();
      expect(
        find.text("You can't answer in this chat any more."),
        findsAtLeastNWidgets(1),
      );
      expect(find.byType(RelayButton), findsNothing);
    },
  );

  testWidgets(
    'layout at 320 wide with 200% text stacks buttons and wraps names',
    (tester) async {
      final repo = FakeFiresideRepository()
        ..questions['2026-12-31'] = const FiresideQuestion(
          first: 'fresh coffee smell',
          second: 'peanut butter',
        )
        ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);

      for (final direction in TextDirection.values) {
        await _pump(
          tester,
          repository: repo,
          width: 280,
          textScaler: doubleTextScaler,
          direction: direction,
          peerName: '@averylongusername_1234567890',
        );
        expect(tester.takeException(), isNull);
        expect(_cutTexts(tester, direction), isEmpty);

        final firstRect = tester.getRect(
          find.widgetWithText(RelayButton, 'Fresh coffee smell'),
        );
        final secondRect = tester.getRect(
          find.widgetWithText(RelayButton, 'Peanut butter'),
        );
        // Stacked under each other when they don't fit side by side.
        expect(secondRect.top, greaterThanOrEqualTo(firstRect.bottom));
        expect(firstRect.width, secondRect.width);
      }

      // Both answered with long names and long choices at 200% text.
      repo.setAnswers(
        'c-1',
        firesideTodayId,
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      );
      await _pump(
        tester,
        repository: repo,
        width: 280,
        textScaler: doubleTextScaler,
        peerName: '@averylongusername_1234567890',
      );
      expect(tester.takeException(), isNull);
      expect(_cutTexts(tester, TextDirection.ltr), isEmpty);
      const longHandle = '@averylongusername_1234567890';
      final nameParagraph = tester.renderObject<RenderParagraph>(
        find.text(longHandle),
      );
      expect(
        nameParagraph
            .getBoxesForSelection(
              const TextSelection(
                baseOffset: 0,
                extentOffset: longHandle.length,
              ),
            )
            .length,
        greaterThan(1),
      );
    },
  );

  for (final look in RelayLook.values) {
    testWidgets('48 dp targets and contrast in ${look.name}', (tester) async {
      final handle = tester.ensureSemantics();
      final repo = FakeFiresideRepository()
        ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
      await _pump(tester, repository: repo, look: look);
      await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      await expectLater(tester, meetsGuideline(textContrastGuideline));
      handle.dispose();
    });
  }
}
