import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../support/taste_app.dart';

const _network = RelayFailure(RelayErrorCode.network);
const _leave = 'Leave and delete my Memes data';

void main() {
  testWidgets('loading, an error with Retry, then the way in', (tester) async {
    final area = FakeTasteRepository(const TasteNewcomer());
    final gate = area.gates['access'] = Completer<void>();
    area.failures['access'] = _network;
    final app = TasteApp(area);
    await app.pump(tester, settle: false);
    expect(find.text('Loading Memes'), findsOneWidget);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    expect(find.text('See how it works'), findsNothing);
    area.failures.clear();
    await tapText(tester, 'Retry');
    expect(find.text('See how it works'), findsOneWidget);
    expect(area.calls, ['access', 'access'], reason: 'nothing else loads');
  });

  testWidgets('not available: a short page, also for every link', (
    tester,
  ) async {
    final area = FakeTasteRepository(const TasteUnavailable());
    final app = TasteApp(area);
    await app.pump(tester);
    for (final name in [
      TasteRoutes.hubName,
      TasteRoutes.joinName,
      TasteRoutes.deckName,
      TasteRoutes.yoursName,
      TasteRoutes.introductionName,
      TasteRoutes.settingsName,
      TasteRoutes.profileName,
    ]) {
      app.router.goNamed(name);
      await tester.pumpAndSettle();
      expect(find.textContaining('not open right now'), findsOneWidget);
      expect(find.text(_leave), findsNothing);
    }
    expect(area.calls.toSet(), {'access'}, reason: 'no Memes data loads');
  });

  testWidgets('a status that fails later closes the area, with the way to try '
      'again', (tester) async {
    final area = FakeTasteRepository(tasteMember());
    final app = TasteApp(area);
    await app.pump(tester);
    app.router.goNamed(TasteRoutes.deckName);
    await tester.pumpAndSettle();
    area.failures['access'] = const RelayFailure(RelayErrorCode.network);
    await app.container.read(tasteAccessProvider.notifier).refresh();
    await tester.pumpAndSettle();
    expect(find.textContaining('not open right now'), findsOneWidget);
    expect(find.text(_leave), findsOneWidget);
    expect(find.text('Report this person'), findsOneWidget);
    area.failures.clear();
    await tapText(tester, 'Retry');
    expect(find.textContaining('not open right now'), findsNothing);
  });

  testWidgets('not available with data left: only leaving', (tester) async {
    final area = FakeTasteRepository(const TasteUnavailable(leaveId: 'm-1'));
    final app = TasteApp(area);
    await app.pump(tester);
    expect(find.textContaining('not open right now'), findsOneWidget);
    expect(find.bySubtype<ButtonStyleButton>(), findsOneWidget);
    await tapText(tester, _leave);
    await tapText(tester, 'Cancel');
    expect(area.called('leave'), isEmpty);
    await tapText(tester, _leave);
    await tapText(tester, 'Leave and delete');
    expect(area.called('leave'), ['leave m-1']);
    expect(find.text(_leave), findsNothing);
    expect(find.textContaining('not open right now'), findsOneWidget);
  });

  testWidgets('not available with an open introduction: reporting', (
    tester,
  ) async {
    final area = FakeTasteRepository(
      const TasteUnavailable(introductionId: 'i-1'),
    );
    await TasteApp(area).pump(tester);
    expect(find.bySubtype<ButtonStyleButton>(), findsOneWidget);
    expect(find.text(_leave), findsNothing);
    Future<void> report() async {
      await tapText(tester, 'Report this person');
      await tapText(tester, 'Insults or harassment');
      await tapText(tester, 'Continue');
      expect(find.textContaining('also blocks this person'), findsOneWidget);
      await tapText(tester, 'Report and block');
    }

    area.failures['report'] = _network;
    await report();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    area
      ..failures.clear()
      ..current = const TasteUnavailable(leaveId: 'm-1');
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    await report();
    expect(find.text('Reported and blocked.'), findsOneWidget);
    expect(find.text('Report this person'), findsNothing);
    expect(find.text(_leave), findsOneWidget);
    expect(area.calls.toSet(), {'access', 'report i-1 harassment'});
  });

  testWidgets('not available with both: reporting and leaving', (tester) async {
    await TasteApp(
      FakeTasteRepository(
        const TasteUnavailable(leaveId: 'm-1', introductionId: 'i-1'),
      ),
    ).pump(tester);
    expect(find.text('Report this person'), findsOneWidget);
    expect(find.text(_leave), findsOneWidget);
    expect(find.bySubtype<ButtonStyleButton>(), findsNWidgets(2));
  });

  testWidgets('a match shows here and opens its chat', (tester) async {
    final area = FakeTasteRepository(tasteMember(), cards: 21)..answerCards(20);
    final app = TasteApp(area);
    await app.pump(tester);
    expect(find.text('You both said yes'), findsNothing);
    area.introductionState = (
      introduction: tasteIntroduction(
        reply: IntroductionReply.interested,
        conversationId: 'c-9',
      ),
      reason: null,
    );
    await tester.fling(find.byType(ListView), const Offset(0, 400), 1000);
    await tester.pumpAndSettle();
    expect(find.text('You both said yes'), findsOneWidget);
    await tapText(tester, 'Open the chat');
    expect(app.opened, ['c-9']);
  });

  testWidgets('the introduction opens up to date', (tester) async {
    final area = FakeTasteRepository(tasteMember());
    final app = TasteApp(area);
    await app.pump(tester);
    area.introductionState = (
      introduction: null,
      reason: NoIntroduction.waiting,
    );
    await tapText(tester, 'Introduction');
    expect(app.location, '/memes/introduction');
    expect(find.text('Nobody right now'), findsOneWidget);
  });

  testWidgets('refused: said neutrally, and nothing to do', (tester) async {
    final app = TasteApp(FakeTasteRepository(const TasteRefused()));
    await app.pump(tester);
    expect(find.textContaining('not available to you'), findsOneWidget);
    expect(find.textContaining(RegExp('18|age |old|adult')), findsNothing);
    expect(find.bySubtype<ButtonStyleButton>(), findsNothing);
  });

  testWidgets('a member sees the next card, the way to 20 and the places', (
    tester,
  ) async {
    final area = FakeTasteRepository(tasteMember(paused: true))
      ..answerCards(2, likes: 1);
    final app = TasteApp(area);
    await app.pump(tester);
    expect(find.textContaining('You are paused'), findsOneWidget);
    expect(tester.widget<CardFace>(find.byType(CardFace)).card.id, 'card-3');
    expect(find.text('3 cards left'), findsOneWidget);
    expect(
      find.text('Nobody is introduced to you until you resume.'),
      findsOneWidget,
    );
    for (final (row, path) in [
      ('Swipe on cards', '/memes/cards'),
      ('Introduction', '/memes/introduction'),
      ('Your taste', '/memes/yours'),
    ]) {
      await tapText(tester, row);
      expect(app.location, path);
      app.router.pop();
      await tester.pumpAndSettle();
    }
    await tester.tap(find.byTooltip('Memes settings'));
    await tester.pumpAndSettle();
    expect(app.location, '/memes/settings');
  });

  testWidgets('pulling reads again and says when that failed', (tester) async {
    final area = FakeTasteRepository(tasteMember());
    final app = TasteApp(area);
    await app.pump(tester);
    area.cards = tasteCards(6);
    Future<void> pull() async {
      await tester.fling(find.byType(ListView), const Offset(0, 400), 1000);
      await tester.pumpAndSettle();
    }

    await pull();
    expect(find.text('6 cards left'), findsOneWidget);
    area.failures['access'] = _network;
    await pull();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
    // ADR-066: a status that fails shows the not-available page.
    expect(find.textContaining('not open right now'), findsOneWidget);
    expect(find.text('6 cards left'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);
  });

  testWidgets('pulling asks for the access first, and nothing more for '
      'somebody who is no member any more', (tester) async {
    final area = FakeTasteRepository(tasteMember());
    await TasteApp(area).pump(tester);
    area
      ..current = const TasteUnavailable()
      ..calls.clear();
    await tester.fling(find.byType(ListView), const Offset(0, 400), 1000);
    await tester.pumpAndSettle();
    expect(find.textContaining('not open right now'), findsOneWidget);
    expect(area.calls, ['access']);
  });

  testWidgets('another account shows nothing of the one before', (
    tester,
  ) async {
    final app = TasteApp(
      FakeTasteRepository(tasteMember(paused: true))..answerCards(2),
    );
    await app.pump(tester);
    final next = FakeTasteRepository(const TasteNewcomer());
    final gate = next.gates['access'] = Completer<void>();
    app.changeAccount(next);
    await tester.pump();
    expect(find.text('Loading Memes'), findsOneWidget);
    expect(find.textContaining('You are paused'), findsNothing);
    expect(find.byType(CardFace), findsNothing);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('See how it works'), findsOneWidget);
  });
  testWidgets('next steps follow membership, progress and introduction', (
    tester,
  ) async {
    for (final (paused, enabled, count, reply, matched, title) in [
      (true, false, 0, null, false, 'You are paused'),
      (false, false, 0, null, false, 'Introductions are off'),
      (false, true, 19, null, false, 'First, sort some memes'),
      (false, true, 20, null, false, 'We are looking for somebody'),
      (false, true, 20, null, false, 'Meet somebody'),
      (
        false,
        true,
        20,
        IntroductionReply.interested,
        false,
        'You said: interested',
      ),
      (false, true, 20, IntroductionReply.notNow, false, 'You said: not now'),
      (
        false,
        true,
        20,
        IntroductionReply.interested,
        true,
        'You both said yes',
      ),
    ]) {
      await tester.pumpWidget(const SizedBox());
      final area =
          FakeTasteRepository(
              tasteMember(paused: paused, introductions: enabled),
              cards: 21,
            )
            ..answerCards(count)
            ..introductionState = (
              introduction: title.startsWith(RegExp('First|We are'))
                  ? null
                  : tasteIntroduction(
                      reply: reply,
                      conversationId: matched ? 'c-9' : null,
                    ),
              reason: NoIntroduction.waiting,
            );
      await TasteApp(area).pump(tester, textScale: 2);
      expect(find.text(title), findsOneWidget);
      final (body, button) = switch (title) {
        'You are paused' => (
          'Nobody is introduced to you until you resume.',
          'Open Memes settings',
        ),
        'Introductions are off' => (
          'You can sort memes, but you will not meet anybody until you switch introductions on.',
          'Switch on in settings',
        ),
        'First, sort some memes' => (
          'Like the ones that make you laugh. After 20 answers we can look for somebody with the same humour. You have 19.',
          'Swipe on cards',
        ),
        'We are looking for somebody' => (
          "When we find somebody who laughs at the same things, you see them here. It can take a while, and we can't promise it.",
          'Swipe on cards',
        ),
        'Meet somebody' => (
          'Look at what you both like, then say whether you are interested.',
          'See the introduction',
        ),
        'You said: interested' => (
          'If they say yes too, a chat opens. You only hear about it if you both say yes.',
          'See the introduction',
        ),
        'You said: not now' => (
          'You can change your answer until this introduction closes.',
          'See the introduction',
        ),
        _ => ('You and Mango both said yes.', 'Open the chat'),
      };
      if (!matched) expect(find.text(body), findsOneWidget);
      expect(find.text(button), findsOneWidget);
      expect(tester.takeException(), isNull);
    }
  });
  testWidgets('what somebody already has stays within reach', (tester) async {
    for (final (paused, enabled, count, matched, titles) in [
      (true, true, 20, true, ['You are paused', 'You both said yes']),
      (false, false, 20, true, ['Introductions are off', 'You both said yes']),
      (false, true, 19, true, ['You both said yes']),
      (false, true, 19, false, ['Meet somebody']),
    ]) {
      await tester.pumpWidget(const SizedBox());
      final area =
          FakeTasteRepository(
              tasteMember(paused: paused, introductions: enabled),
              cards: 21,
            )
            ..answerCards(count)
            ..introductionState = (
              introduction: tasteIntroduction(
                conversationId: matched ? 'c-9' : null,
              ),
              reason: null,
            );
      final app = TasteApp(area);
      await app.pump(tester);
      for (final title in titles) {
        expect(find.text(title), findsOneWidget);
      }
      expect(find.text('First, sort some memes'), findsNothing);
      await tester.scrollUntilVisible(find.text('Swipe on cards'), 100);
      expect(find.text('Swipe on cards'), findsOneWidget);
      if (matched) {
        await tester.scrollUntilVisible(find.text('Open the chat'), -100);
        await tapText(tester, 'Open the chat');
        expect(app.opened, ['c-9']);
      }
    }
  });

  testWidgets('says that somebody can turn up only while we look', (
    tester,
  ) async {
    const says = 'When we find somebody, you see them here.';
    for (final (member, introduction, expected) in [
      (tasteMember(), null, true),
      (tasteMember(), tasteIntroduction(), false),
      (tasteMember(), tasteIntroduction(conversationId: 'c-9'), false),
      (tasteMember(paused: true), null, false),
      (tasteMember(introductions: false), null, false),
    ]) {
      await tester.pumpWidget(const SizedBox());
      final area = FakeTasteRepository(member, cards: 25)
        ..answerCards(20)
        ..introductionState = (
          introduction: introduction,
          reason: introduction == null ? NoIntroduction.waiting : null,
        );
      await TasteApp(area).pump(tester);
      await tester.scrollUntilVisible(
        find.text('Your counts. Only you see them.'),
        200,
      );
      expect(find.text('Introduction'), findsOneWidget);
      expect(find.text(says), expected ? findsOneWidget : findsNothing);
    }
  });
}
