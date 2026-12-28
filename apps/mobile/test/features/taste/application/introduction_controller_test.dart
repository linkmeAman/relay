import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/application/introduction_controller.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/application/taste_result.dart';
import 'package:relay/features/taste/data/taste_repository.dart';
import 'package:relay/features/taste/domain/taste_models.dart';

import '../../../support/taste_fakes.dart';

const _network = RelayFailure(RelayErrorCode.network);
const _closed = RelayFailure(RelayErrorCode.notFound);

void main() {
  late FakeTasteRepository area;
  late ProviderContainer providers;
  late ProviderSubscription<IntroductionView> screen;

  setUp(() async {
    area = FakeTasteRepository(tasteMember());
    providers = ProviderContainer(overrides: tasteOverrides(area));
    addTearDown(providers.dispose);
    providers.listen(tasteAccessProvider, (_, _) {});
    await pumpEventQueue();
    screen = providers.listen(introductionProvider, (_, _) {});
    await pumpEventQueue();
  });

  IntroductionController controller() =>
      providers.read(introductionProvider.notifier);
  IntroductionOpen shown() => screen.read() as IntroductionOpen;
  Future<TasteResult?> reply(IntroductionReply reply) =>
      controller().reply('i-1', reply);

  test('the answer can change, and the same one is not sent twice', () async {
    expect(shown().introduction.reply, isNull);
    expect(await reply(IntroductionReply.interested), isA<TasteDone>());
    expect(shown().introduction.reply, IntroductionReply.interested);
    expect(await reply(IntroductionReply.interested), isNull);
    expect(await reply(IntroductionReply.notNow), isA<TasteDone>());
    expect(shown().introduction.reply, IntroductionReply.notNow);
    expect(area.called('reply'), ['reply i-1 interested', 'reply i-1 notNow']);
  });

  test('a double tap asks once', () async {
    final gate = area.gates['reply'] = Completer<void>();
    final first = reply(IntroductionReply.interested);
    expect(shown().busy, isTrue);
    expect(shown().introduction.reply, isNull, reason: 'not confirmed yet');
    expect(await reply(IntroductionReply.notNow), isNull);
    expect(await controller().report('i-1', TasteReportReason.spam), isNull);
    gate.complete();
    await first;
    expect(area.called('reply'), hasLength(1));
  });

  test('a match names its chat', () async {
    area.chat = 'c-9';
    await reply(IntroductionReply.interested);
    final match = screen.read() as IntroductionMatched;
    expect((match.nickname, match.conversationId), ('Mango', 'c-9'));
  });

  test('a match that the other person made shows with the next read of the '
      'access', () async {
    await reply(IntroductionReply.interested);
    area.introductionState = (
      introduction: tasteIntroduction(
        reply: IntroductionReply.interested,
        conversationId: 'c-9',
      ),
      reason: null,
    );
    await providers.read(tasteAccessProvider.notifier).refresh();
    await pumpEventQueue();
    final match = screen.read() as IntroductionMatched;
    expect((match.nickname, match.conversationId), ('Mango', 'c-9'));
  });

  test('a quiet read that fails, or a reply on its way, changes '
      'nothing', () async {
    area.failures['introduction'] = _closed;
    await providers.read(tasteAccessProvider.notifier).refresh();
    await pumpEventQueue();
    expect(shown().introduction.nickname, 'Mango');
    expect(area.called('access'), hasLength(2), reason: 'and asks no more');

    area.failures.clear();
    final gate = area.gates['reply'] = Completer<void>();
    final result = reply(IntroductionReply.interested);
    final reads = area.called('introduction').length;
    await providers.read(tasteAccessProvider.notifier).refresh();
    await pumpEventQueue();
    expect(area.called('introduction'), hasLength(reads));
    gate.complete();
    expect(await result, isA<TasteDone>());
  });

  test('a page that looks by itself: failures change nothing and are told, a '
      'refusal has the access read once', () async {
    bool wanted() => true;
    area.failures['introduction'] = _network;
    expect(await controller().look(wanted: wanted), isFalse);
    expect(shown().introduction.nickname, 'Mango');
    expect(area.called('access'), hasLength(1));

    area
      ..failures['introduction'] = _closed
      ..calls.clear();
    expect(await controller().look(wanted: wanted), isFalse);
    await pumpEventQueue();
    expect(area.calls, ['introduction', 'access', 'introduction']);
    expect(shown().introduction.nickname, 'Mango');

    area
      ..failures.clear()
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    expect(await controller().look(wanted: () => false), isTrue);
    expect(shown().introduction.nickname, 'Mango', reason: 'not wanted now');
    expect(await controller().look(wanted: wanted), isTrue);
    expect(screen.read(), isA<IntroductionNone>());
  });

  test('a page that joins a read after the access: a refusal has the access '
      'read once', () async {
    bool wanted() => true;
    for (final (joins, calls) in [
      (true, ['introduction', 'access', 'introduction']),
      (false, ['introduction']),
    ]) {
      final gate = area.gates['introduction'] = Completer<void>();
      area
        ..failures['introduction'] = _closed
        ..calls.clear();
      controller().refresh();
      final look = joins ? controller().look(wanted: wanted) : null;
      await pumpEventQueue();
      expect(area.calls, ['introduction'], reason: 'one read for both');
      gate.complete();
      if (look != null) expect(await look, isFalse);
      await pumpEventQueue();
      expect(area.calls, calls, reason: 'joins: $joins');
      expect(shown().introduction.nickname, 'Mango');
    }
  });

  test('an area that answers no introduction is not asked for ever', () async {
    screen.close();
    await pumpEventQueue();
    area
      ..failures['introduction'] = _closed
      ..calls.clear();
    screen = providers.listen(introductionProvider, (_, _) {});
    await pumpEventQueue();
    expect(screen.read(), isA<IntroductionFailed>());
    expect(area.calls, ['introduction', 'access', 'introduction']);
  });

  test('somebody who is no member any more has none read', () async {
    area
      ..current = const TasteUnavailable()
      ..calls.clear();
    await providers.read(tasteAccessProvider.notifier).refresh();
    await pumpEventQueue();
    expect(area.calls, ['access']);
    expect(screen.read(), isA<IntroductionLoading>());
  });

  test('a failed answer keeps the old one', () async {
    area.failures['reply'] = _network;
    expect(await reply(IntroductionReply.interested), isA<TasteFailed>());
    expect(shown().introduction.reply, isNull);
    expect(shown().busy, isFalse);
  });

  test('an introduction that closed is read again', () async {
    area
      ..failures['reply'] = _closed
      ..introductionState = (
        introduction: null,
        reason: NoIntroduction.waiting,
      );
    expect(await reply(IntroductionReply.interested), isA<TasteFailed>());
    await pumpEventQueue();
    expect((screen.read() as IntroductionNone).reason, NoIntroduction.waiting);
  });

  test('a report names its introduction', () async {
    expect(await controller().report('old', TasteReportReason.spam), isNull);
    expect(
      await controller().report('i-1', TasteReportReason.threat),
      isA<TasteDone>(),
    );
    expect(screen.read(), isA<IntroductionReported>());
    expect(area.called('report'), ['report i-1 threat']);
  });

  test('a report that fails after the page closed is still told', () async {
    final gate = area.gates['report'] = Completer<void>();
    area.failures['report'] = _network;
    final result = controller().report('i-1', TasteReportReason.spam);
    screen.close();
    await pumpEventQueue();
    gate.complete();
    expect(await result, isA<TasteFailed>());
    await pumpEventQueue();
    expect(providers.read(introductionProvider.exists), isFalse);
  });

  test('switching introductions on reads again', () async {
    area.introductionState = (
      introduction: null,
      reason: NoIntroduction.switchedOff,
    );
    final membership =
        ((providers.read(tasteAccessProvider) as TasteAccessReady).access
                as TasteMember)
            .membership;
    await providers
        .read(tasteAccessProvider.notifier)
        .setIntroductions(membership, false);
    await pumpEventQueue();
    expect(
      (screen.read() as IntroductionNone).reason,
      NoIntroduction.switchedOff,
    );
  });

  test('after an account change nothing late arrives', () async {
    for (final fails in [false, true]) {
      final old = providers.read(tasteRepositoryProvider) as FakeTasteRepository
        ..chat = 'c-old';
      final gate = old.gates['reply'] = Completer<void>();
      if (fails) old.failures['reply'] = _closed;
      final result = reply(IntroductionReply.interested);
      final next = FakeTasteRepository(tasteMember(id: 'm-2'));
      providers.updateOverrides(tasteOverrides(next, account: 'b'));
      await pumpEventQueue();
      gate.complete();
      expect(await result, isNull);
      await pumpEventQueue();
      expect(shown().introduction.reply, isNull);
      expect(next.called('reply'), isEmpty);
    }
  });
}
