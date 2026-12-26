import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/application/taste_deck.dart';
import 'package:relay/features/taste/application/taste_deck_controller.dart';
import 'package:relay/features/taste/application/taste_result.dart';
import 'package:relay/features/taste/domain/taste_models.dart';

import '../../../support/taste_fakes.dart';

const _network = RelayFailure(RelayErrorCode.network);
const _storage = RelayFailure(RelayErrorCode.storage);

void main() {
  late FakeTasteRepository area;
  late ProviderContainer providers;
  late ProviderSubscription<TasteDeckState> screen;
  final provider = tasteDeckProvider((membershipId: 'm-1', language: 'en'));

  void open([FakeTasteRepository? repository]) {
    area = repository ?? FakeTasteRepository(tasteMember());
    providers = ProviderContainer(overrides: tasteOverrides(area));
    addTearDown(providers.dispose);
    screen = providers.listen(provider, (_, _) {});
  }

  TasteDeck deck() => providers.read(provider) as TasteDeck;
  TasteDeckController controller() => providers.read(provider.notifier);

  test('starts after the cards answered before, on any phone', () async {
    open(FakeTasteRepository(tasteMember())..answerCards(2, likes: 1));
    expect(screen.read(), isA<TasteDeckLoading>());
    await pumpEventQueue();
    expect(deck().current!.id, 'card-3');
    expect((deck().position, deck().answered), (3, 2));
    expect(deck().likes.single.id, 'card-1');
    expect(deck().canUndo, isFalse);
  });

  test('a refresh reads the answers again, so a card answered on another '
      'phone does not come back', () async {
    open();
    await pumpEventQueue();
    area.answerCards(2, likes: 1);
    await controller().refresh();
    expect(deck().current!.id, 'card-3');
    expect((deck().answered, deck().likes.single.id), (2, 'card-1'));
  });

  test(
    'a refresh keeps what was answered here meanwhile or still waits',
    () async {
      open();
      await pumpEventQueue();
      area.failures['answer'] = _storage;
      controller().answer(TasteAnswer.pass);
      await pumpEventQueue();
      area.kept['card-1'] = const TasteCardAnswer(
        cardId: 'card-1',
        answer: TasteAnswer.like,
      );
      final gate = area.gates['answers'] = Completer<void>();
      final refreshing = controller().refresh();
      await pumpEventQueue();
      controller().answer(TasteAnswer.skip);
      gate.complete();
      await refreshing;
      expect(deck().answers['card-1']!.answer, TasteAnswer.pass);
      expect(deck().answers['card-2']!.answer, TasteAnswer.skip);
      expect(deck().current!.id, 'card-3');
    },
  );

  test('an answer to a card that left the deck counts nowhere', () async {
    open(
      FakeTasteRepository(tasteMember())
        ..kept['gone'] = const TasteCardAnswer(
          cardId: 'gone',
          answer: TasteAnswer.like,
        ),
    );
    await pumpEventQueue();
    expect(deck().likes, isEmpty);
    expect((deck().answered, deck().started), (0, false));
  });

  test('an error, then again', () async {
    open(FakeTasteRepository(tasteMember())..failures['answers'] = _network);
    await pumpEventQueue();
    expect(screen.read(), isA<TasteDeckFailed>());
    area.failures.clear();
    controller().reload();
    await pumpEventQueue();
    expect(deck().cards, hasLength(5));
  });

  test('a deck of a closed membership has the access read again', () async {
    open(
      FakeTasteRepository(tasteMember())
        ..failures['deck'] = const RelayFailure(RelayErrorCode.notFound),
    );
    providers.listen(tasteAccessProvider, (_, _) {});
    await pumpEventQueue();
    controller().reload();
    await pumpEventQueue();
    expect(area.called('access').length, greaterThan(1));
  });

  test('answer, word, undo and take back', () async {
    open();
    await pumpEventQueue();
    controller()
      ..answer(TasteAnswer.like)
      ..toggleTone(TasteTone.soMe);
    expect(deck().toneCount(TasteTone.soMe), 1);
    controller().toggleTone(TasteTone.soMe);
    expect(deck().toneCount(TasteTone.soMe), 0);
    expect(deck().answered, 1);

    controller().answer(TasteAnswer.skip);
    expect(deck().answered, 1, reason: 'a skip is no answer');
    controller().toggleTone(TasteTone.soMe);
    expect(deck().last!.tone, isNull, reason: 'only a like has a word');
    expect(controller().undo(), TasteAnswer.skip);
    expect(controller().undo(), isNull, reason: 'only the latest step');
    expect(deck().current!.id, 'card-2');

    controller().takeBack(deck().cards.first);
    expect(deck().likes, isEmpty);
    expect(deck().current!.id, 'card-1');
    await pumpEventQueue();
    expect(area.kept['card-1']!.answer, TasteAnswer.none);
    expect(area.kept['card-2']!.answer, TasteAnswer.none);
  });

  test('answers are kept one by one, the newest of each card last', () async {
    open();
    await pumpEventQueue();
    final gate = area.gates['answer'] = Completer<void>();
    controller()
      ..answer(TasteAnswer.like)
      ..toggleTone(TasteTone.soMe)
      ..answer(TasteAnswer.pass)
      ..undo();
    await pumpEventQueue();
    expect(area.called('answer'), ['answer card-1 like']);
    gate.complete();
    await pumpEventQueue();
    expect(area.called('answer'), [
      'answer card-1 like',
      'answer card-1 like soMe',
      'answer card-2 none',
    ]);
  });

  test('an answer the phone could not keep waits for Retry', () async {
    open();
    await pumpEventQueue();
    area.failures['answer'] = _storage;
    controller().answer(TasteAnswer.like);
    await pumpEventQueue();
    expect(deck().unkept, isTrue);
    expect(deck().likes, hasLength(1));
    expect(await controller().retry(), isA<TasteFailed>());
    expect(area.called('flush'), isEmpty);

    area.failures.clear();
    expect(await controller().retry(), isA<TasteDone>());
    expect(deck().unkept, isFalse);
    expect(area.kept, contains('card-1'));
    expect(area.called('flush'), hasLength(1));

    area.failures['flush'] = _network;
    expect(await controller().retry(), isA<TasteFailed>());
  });

  test('leaving the screen right after a swipe loses nothing', () async {
    open();
    await pumpEventQueue();
    final gate = area.gates['answer'] = Completer<void>();
    controller()
      ..answer(TasteAnswer.like)
      ..answer(TasteAnswer.pass);
    screen.close();
    await pumpEventQueue();
    gate.complete();
    await pumpEventQueue();
    expect(area.kept, hasLength(2));
    expect(
      providers.read(provider.exists),
      isFalse,
      reason: 'nothing keeps it',
    );
  });

  test('an answer the phone could not keep outlives the screen', () async {
    open();
    await pumpEventQueue();
    area.failures['answer'] = _storage;
    controller()
      ..answer(TasteAnswer.like)
      ..answer(TasteAnswer.pass);
    await pumpEventQueue();
    screen.close();
    await pumpEventQueue();
    expect(providers.read(provider.exists), isFalse);

    // Another account has nothing of it, and nothing is sent for it.
    final other = FakeTasteRepository(tasteMember());
    providers.updateOverrides(tasteOverrides(other, account: 'b'));
    screen = providers.listen(provider, (_, _) {});
    await pumpEventQueue();
    expect((deck().answered, deck().unkept), (0, false));
    expect(other.called('answer'), isEmpty);
    screen.close();
    await pumpEventQueue();

    providers.updateOverrides(tasteOverrides(area));
    screen = providers.listen(provider, (_, _) {});
    await pumpEventQueue();
    expect((deck().answered, deck().unkept), (2, true));
    expect(deck().current!.id, 'card-3');
    area.failures.clear();
    expect(await controller().retry(), isA<TasteDone>());
    expect(deck().unkept, isFalse);
    expect(area.kept.keys, ['card-1', 'card-2']);

    // Taken: it is not sent again.
    final sent = area.called('answer').length;
    screen.close();
    await pumpEventQueue();
    screen = providers.listen(provider, (_, _) {});
    await pumpEventQueue();
    expect(area.called('answer'), hasLength(sent));
  });

  test('coming back saves by itself what waited', () async {
    open();
    await pumpEventQueue();
    area.failures['answer'] = _storage;
    controller().answer(TasteAnswer.like);
    await pumpEventQueue();
    screen.close();
    await pumpEventQueue();
    area.failures.clear();
    screen = providers.listen(provider, (_, _) {});
    await pumpEventQueue();
    expect(area.kept['card-1']!.answer, TasteAnswer.like);
    expect(deck().unkept, isFalse);
  });

  test('leaving Memes drops what waited', () async {
    open();
    final access = providers.listen(tasteAccessProvider, (_, _) {});
    await pumpEventQueue();
    area.failures['answer'] = _storage;
    controller().answer(TasteAnswer.like);
    await pumpEventQueue();
    await providers.read(tasteAccessProvider.notifier).leave('m-1');
    screen.close();
    access.close();
    await pumpEventQueue();
    area.failures.clear();
    final sent = area.called('answer').length;
    screen = providers.listen(provider, (_, _) {});
    await pumpEventQueue();
    expect(deck().answered, 0);
    expect(area.called('answer'), hasLength(sent));
  });

  test('skipped cards come up again, also after returning', () async {
    open(FakeTasteRepository(tasteMember(), cards: 3)..answerCards(1));
    await pumpEventQueue();
    controller()
      ..answer(TasteAnswer.skip)
      ..answer(TasteAnswer.skip);
    await pumpEventQueue();
    screen.close();
    await pumpEventQueue();
    screen = providers.listen(provider, (_, _) {});
    await pumpEventQueue();
    expect(deck().finished, isTrue);
    expect(deck().skipped, hasLength(2));

    controller().showSkipped();
    expect(deck().open.map((card) => card.id), ['card-2', 'card-3']);
    expect(deck().canUndo, isFalse);
    expect(deck().answered, 1);
    await pumpEventQueue();
    expect(area.kept['card-3']!.answer, TasteAnswer.none);
  });

  test('new cards join without touching the answers', () async {
    open();
    await pumpEventQueue();
    controller().answer(TasteAnswer.like);
    area.cards = tasteCards(7);
    await controller().refresh();
    expect((deck().cards.length, deck().likes.length), (7, 1));
    area.failures['deck'] = _network;
    await controller().refresh();
    expect(deck().cards, hasLength(7));
  });

  test('after an account change nothing late arrives', () async {
    open();
    await pumpEventQueue();
    final gate = area.gates['answer'] = Completer<void>();
    controller()
      ..answer(TasteAnswer.like)
      ..answer(TasteAnswer.like);
    final retry = controller().retry();
    final next = FakeTasteRepository(tasteMember(), cards: 3);
    providers.updateOverrides(tasteOverrides(next, account: 'b'));
    await pumpEventQueue();
    gate.complete();
    expect(await retry, isNull);
    await pumpEventQueue();
    expect(area.called('answer'), hasLength(1), reason: 'the rest is dropped');
    expect(next.called('answer'), isEmpty);
    expect((deck().cards.length, deck().likes.length), (3, 0));
  });

  test('a deck that loads late does not replace the one of a new '
      'account', () async {
    final gate = Completer<void>();
    open(FakeTasteRepository(tasteMember())..gates['deck'] = gate);
    final next = FakeTasteRepository(tasteMember(), cards: 3);
    providers.updateOverrides(tasteOverrides(next, account: 'b'));
    await pumpEventQueue();
    gate.complete();
    await pumpEventQueue();
    expect(deck().cards, hasLength(3));
  });

  test('waiting answers are worth a word only after a while', () {
    fakeAsync((time) {
      open();
      final unsent = providers.listen(tasteUnsentProvider, (_, _) {});
      void say(bool waiting) {
        area.unsent.add(waiting);
        time.flushMicrotasks();
      }

      say(true);
      time.elapse(const Duration(milliseconds: 2900));
      say(false);
      time.elapse(const Duration(seconds: 5));
      expect(unsent.read(), isFalse);

      // More answers don't put it off.
      say(true);
      time.elapse(const Duration(seconds: 2));
      say(true);
      time.elapse(const Duration(seconds: 1));
      expect(unsent.read(), isTrue);
      say(false);
      expect(unsent.read(), isFalse);

      say(true);
      unsent.close();
      time.elapse(Duration.zero);
      expect(time.pendingTimers, isEmpty);
    });
  });
}
