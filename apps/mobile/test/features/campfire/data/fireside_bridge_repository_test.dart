import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge_api;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/together.dart' as bridge;
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/data/fireside_bridge_api.dart';
import 'package:relay/features/campfire/data/fireside_bridge_repository.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';

import '../../../support/fake_account_engine.dart';

class _Api implements FiresideBridgeApi {
  final List<String> calls = [];
  final events = StreamController<bridge_chat.ChatChangeEvent>.broadcast();

  bridge.FiresideResult result = bridge.FiresideResult.sent;
  bridge.FiresideAnswers current = const bridge.FiresideAnswers();
  Object? answersError;
  Completer<void>? answersGate;

  @override
  bridge.FiresideQuestion question(String day) {
    calls.add('question $day');
    if (day == 'bad') {
      throw const bridge_api.BridgeError(
        code: 'invalid_input',
        message: 'bad day',
      );
    }
    return const bridge.FiresideQuestion(first: 'mountains', second: 'sea');
  }

  @override
  Future<bridge.FiresideResult> answer({
    required String conversationId,
    required String day,
    required bridge.FiresideChoice choice,
  }) async {
    calls.add('answer $conversationId $day ${choice.name}');
    return result;
  }

  @override
  Future<bridge.FiresideAnswers> answers({
    required String conversationId,
    required String day,
  }) async {
    calls.add('answers $conversationId $day');
    await answersGate?.future;
    if (answersError case final error?) throw error;
    return current;
  }

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() => events.stream;

  void event(String kind, [String? conversationId]) => events.add(
    bridge_chat.ChatChangeEvent(kind: kind, conversationId: conversationId),
  );
}

void main() {
  late _Api api;
  late FiresideBridgeRepository repository;

  setUp(() {
    api = _Api();
    repository = FiresideBridgeRepository(FakeAccountEngine(), api: api);
  });

  tearDown(() async {
    await repository.dispose();
    await api.events.close();
  });

  test('maps question, answers, dayId, and every answer result', () async {
    final question = repository.question('2026-12-31');
    expect(question, const FiresideQuestion(first: 'mountains', second: 'sea'));
    expect(
      () => repository.question('bad'),
      throwsA(
        isA<RelayFailure>().having(
          (e) => e.code,
          'code',
          RelayErrorCode.invalidInput,
        ),
      ),
    );
    expect(repository.dayId(DateTime(2027, 2, 3)), '2027-02-03');

    api.current = const bridge.FiresideAnswers(
      mine: bridge.FiresideChoice.first,
      theirs: bridge.FiresideChoice.second,
    );
    expect(
      await repository.answers('c-1', '2026-12-31'),
      const FiresideAnswers(
        mine: FiresidePick.first,
        theirs: FiresidePick.second,
      ),
    );

    for (final (wire, expected) in [
      (bridge.FiresideResult.sent, FiresideAnswerResult.sent),
      (
        bridge.FiresideResult.alreadyAnswered,
        FiresideAnswerResult.alreadyAnswered,
      ),
      (bridge.FiresideResult.cannotShare, FiresideAnswerResult.cannotShare),
    ]) {
      api.result = wire;
      expect(
        await repository.answer('c-1', '2026-12-31', FiresidePick.second),
        expected,
      );
    }
  });

  test(
    'watchAnswers refreshes on relevant chat events and own answers',
    () async {
      final seen = <FiresideAnswers>[];
      final sub = repository.watchAnswers('c-1', '2026-12-31').listen(seen.add);
      await pumpEventQueue();
      expect(seen, [const FiresideAnswers()]);

      // Unrelated conversation or kind causes no re-query.
      api.calls.clear();
      api
        ..event('messages', 'c-2')
        ..event('conversations');
      await pumpEventQueue();
      expect(api.calls, isEmpty);

      // Peer message arrives in c-1.
      api.current = const bridge.FiresideAnswers(
        theirs: bridge.FiresideChoice.second,
      );
      api.event('messages', 'c-1');
      await pumpEventQueue();
      expect(seen.last, const FiresideAnswers(theirs: FiresidePick.second));

      // Own answer updates the watcher.
      api.current = const bridge.FiresideAnswers(
        mine: bridge.FiresideChoice.first,
        theirs: bridge.FiresideChoice.second,
      );
      await repository.answer('c-1', '2026-12-31', FiresidePick.first);
      await pumpEventQueue();
      expect(
        seen.last,
        const FiresideAnswers(
          mine: FiresidePick.first,
          theirs: FiresidePick.second,
        ),
      );

      // resync_all also re-queries.
      api.current = const bridge.FiresideAnswers(
        mine: bridge.FiresideChoice.first,
        theirs: bridge.FiresideChoice.first,
      );
      api.event('resync_all');
      await pumpEventQueue();
      expect(
        seen.last,
        const FiresideAnswers(
          mine: FiresidePick.first,
          theirs: FiresidePick.first,
        ),
      );

      await sub.cancel();
    },
  );

  test(
    'coalesces changes during an in-flight read and recovers from errors',
    () async {
      final seen = <Object>[];
      final gate = api.answersGate = Completer<void>();
      final sub = repository
          .watchAnswers('c-1', '2026-12-31')
          .listen(seen.add, onError: seen.add);
      await pumpEventQueue();
      api.current = const bridge.FiresideAnswers(
        mine: bridge.FiresideChoice.first,
      );
      api.event('pending', 'c-1');
      api.answersGate = null;
      gate.complete();
      await pumpEventQueue();
      expect(seen, [const FiresideAnswers(mine: FiresidePick.first)]);

      api.answersError = const RelayFailure(RelayErrorCode.storage);
      api.event('messages', 'c-1');
      await pumpEventQueue();
      expect(seen.last, isA<RelayFailure>());

      api.answersError = null;
      api.event('messages', 'c-1');
      await pumpEventQueue();
      expect(seen.last, const FiresideAnswers(mine: FiresidePick.first));
      await sub.cancel();
    },
  );

  test('a change during a failing read is read again', () async {
    final seen = <Object>[];
    final gate = api.answersGate = Completer<void>();
    api.answersError = const RelayFailure(RelayErrorCode.storage);
    final sub = repository
        .watchAnswers('c-1', '2026-12-31')
        .listen(
          seen.add,
          onError: (Object error) {
            seen.add(error);
            api.answersError = null;
          },
        );
    await pumpEventQueue();
    api.current = const bridge.FiresideAnswers(
      mine: bridge.FiresideChoice.first,
    );
    api.event('messages', 'c-1');
    await pumpEventQueue();
    api.answersGate = null;
    gate.complete();
    await pumpEventQueue();
    expect(seen, [
      isA<RelayFailure>(),
      const FiresideAnswers(mine: FiresidePick.first),
    ]);
    await sub.cancel();
  });

  test('reads that keep failing stop until the next change', () async {
    final seen = <Object>[];
    final gate = api.answersGate = Completer<void>();
    api.answersError = const RelayFailure(RelayErrorCode.storage);
    final sub = repository
        .watchAnswers('c-1', '2026-12-31')
        .listen(seen.add, onError: seen.add);
    await pumpEventQueue();
    api.event('messages', 'c-1');
    await pumpEventQueue();
    api.answersGate = null;
    gate.complete();
    await pumpEventQueue();
    // One read more for the change, and no third one.
    expect(api.calls, hasLength(2));
    expect(seen, [isA<RelayFailure>(), isA<RelayFailure>()]);
    await sub.cancel();
  });

  test('watchAnswers closes when the account ends', () async {
    final done = expectLater(
      repository.watchAnswers('c-1', '2026-12-31'),
      emitsThrough(emitsDone),
    );
    await pumpEventQueue();
    await api.events.close();
    await done;
  });
}
