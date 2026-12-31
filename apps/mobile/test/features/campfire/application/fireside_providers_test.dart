import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/application/fireside_providers.dart';
import 'package:relay/features/campfire/data/fireside_repository.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';

import '../../../support/fireside_fakes.dart';
import '../../../support/pump.dart';

void main() {
  test(
    'FiresideActions prevents double tap and resets buttons on error',
    () async {
      final repository = FakeFiresideRepository();
      final container = ProviderContainer.test(
        overrides: firesideOverrides(
          repository,
          account: ('https://chat.example', 'u-1'),
        ),
      );

      final gate = repository.answerGate = Completer<void>();
      final firstCall = container
          .read(firesideActionsProvider.notifier)
          .answer(
            conversationId: 'c-1',
            day: firesideTodayId,
            choice: FiresidePick.first,
          );
      final secondCall = container
          .read(firesideActionsProvider.notifier)
          .answer(
            conversationId: 'c-1',
            day: firesideTodayId,
            choice: FiresidePick.second,
          );
      expect(
        container.read(firesideActionsProvider)[(
          conversationId: 'c-1',
          day: firesideTodayId,
        )],
        FiresidePick.first,
      );
      gate.complete();
      expect(await firstCall, FiresideAnswerResult.sent);
      expect(await secondCall, isNull);
      expect(repository.answerCalls, hasLength(1));
      expect(container.read(firesideActionsProvider), isEmpty);

      repository.answerFailure = const RelayFailure(RelayErrorCode.network);
      await expectLater(
        container
            .read(firesideActionsProvider.notifier)
            .answer(
              conversationId: 'c-1',
              day: firesideTodayId,
              choice: FiresidePick.second,
            ),
        throwsA(isA<RelayFailure>()),
      );
      expect(container.read(firesideActionsProvider), isEmpty);
    },
  );

  test(
    'an old account answer cannot clear or signal the new account',
    () async {
      final first = FakeFiresideRepository()..answerGate = Completer<void>();
      final second = FakeFiresideRepository()..answerGate = Completer<void>();
      var repository = first;
      var account = ('https://chat.example', 'u-1');
      final container = ProviderContainer.test(
        overrides: [
          firesideAccountProvider.overrideWith((ref) => account),
          firesideRepositoryProvider.overrideWith((ref) => repository),
        ],
      );
      const key = (conversationId: 'c-1', day: firesideTodayId);
      final actions = container.listen(firesideActionsProvider, (_, _) {});
      final signal = container.listen(
        firesideChatSignalProvider('c-1'),
        (_, _) {},
      );
      addTearDown(actions.close);
      addTearDown(signal.close);
      final oldAnswer = container
          .read(firesideActionsProvider.notifier)
          .answer(
            conversationId: key.conversationId,
            day: key.day,
            choice: FiresidePick.first,
          );

      account = ('https://chat.example', 'u-2');
      repository = second;
      container.invalidate(firesideAccountProvider);
      container.invalidate(firesideRepositoryProvider);
      expect(actions.read(), isEmpty);
      expect(signal.read(), 0);
      final newAnswer = container
          .read(firesideActionsProvider.notifier)
          .answer(
            conversationId: key.conversationId,
            day: key.day,
            choice: FiresidePick.second,
          );
      first.answerGate!.complete();
      await oldAnswer;
      expect(actions.read()[key], FiresidePick.second);
      expect(signal.read(), 0);
      second.answerGate!.complete();
      await newAnswer;
      expect(actions.read(), isEmpty);
      expect(signal.read(), 1);
    },
  );

  test('a result is read out once per question and account', () {
    var account = ('https://chat.example', 'u-1');
    final container = ProviderContainer.test(
      overrides: [firesideAccountProvider.overrideWith((ref) => account)],
    );
    bool claim(String chat, String day) {
      final provider = firesideSpokenProvider((conversationId: chat, day: day));
      container.listen(provider, (_, _) {});
      return container.read(provider.notifier).claim();
    }

    expect(claim('c-1', firesideTodayId), isTrue);
    expect(claim('c-1', firesideTodayId), isFalse);
    expect(claim('c-2', firesideTodayId), isTrue);
    expect(claim('c-1', '2026-12-30'), isTrue);

    account = ('https://chat.example', 'u-2');
    container.invalidate(firesideAccountProvider);
    expect(claim('c-1', firesideTodayId), isTrue);
    expect(claim('c-1', firesideTodayId), isFalse);
  });

  test('firesideTodayProvider rolls over at midnight', () {
    fakeAsync((async) {
      var now = DateTime(2026, 12, 31, 23, 59, 30);
      final repository = FakeFiresideRepository();
      final container = ProviderContainer.test(
        overrides: firesideOverrides(repository, clock: () => now),
      );
      final sub = container.listen(firesideTodayProvider, (_, _) {});
      addTearDown(sub.close);
      expect(sub.read(), '2026-12-31');

      now = DateTime(2027, 1, 1, 0, 0, 0);
      async.elapse(const Duration(seconds: 30));
      expect(sub.read(), '2027-01-01');
    });
  });

  test(
    'firesideAnswersProvider refreshes cleanly after account change',
    () async {
      final repo1 = FakeFiresideRepository()
        ..setAnswers('c-1', firesideTodayId, mine: FiresidePick.first);
      final repo2 = FakeFiresideRepository()
        ..setAnswers('c-1', firesideTodayId, theirs: FiresidePick.second);
      var currentRepo = repo1;
      var currentAccount = ('https://chat.example', 'u-1');

      final container = ProviderContainer.test(
        overrides: [
          firesideAccountProvider.overrideWith((ref) => currentAccount),
          firesideRepositoryProvider.overrideWith((ref) => currentRepo),
        ],
      );
      final key = (conversationId: 'c-1', day: firesideTodayId);
      final sub = container.listen(firesideAnswersProvider(key), (_, _) {});
      addTearDown(sub.close);

      await Future<void>.delayed(Duration.zero);
      expect(sub.read().value, const FiresideAnswers(mine: FiresidePick.first));

      currentAccount = ('https://chat.example', 'u-2');
      currentRepo = repo2;
      container.invalidate(firesideAccountProvider);
      container.invalidate(firesideRepositoryProvider);

      // Immediately drops the old account's cached answers while loading.
      expect(sub.read().value, isNull);
      await Future<void>.delayed(Duration.zero);
      expect(
        sub.read().value,
        const FiresideAnswers(theirs: FiresidePick.second),
      );
    },
  );

  testWidgets(
    'retryFiresideAnswers reloads the stream for the current account',
    (tester) async {
      final repository = FakeFiresideRepository()
        ..answersFailure = const RelayFailure(RelayErrorCode.network);
      const key = (conversationId: 'c-1', day: firesideTodayId);
      late WidgetRef captured;

      await tester.pumpWidget(
        relayTestApp(
          Consumer(
            builder: (context, ref, _) {
              captured = ref;
              final state = ref.watch(firesideAnswersProvider(key));
              return Text(
                state.when(
                  data: (a) => 'data:${a.mine}:${a.theirs}',
                  loading: () => 'loading',
                  error: (e, _) => 'error:$e',
                ),
              );
            },
          ),
          overrides: firesideOverrides(
            repository,
            account: ('https://chat.example', 'u-1'),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.textContaining('error:'), findsOneWidget);
      expect(repository.answersCalls, 1);

      repository
        ..answersFailure = null
        ..stored[('c-1', firesideTodayId)] = const FiresideAnswers(
          theirs: FiresidePick.first,
        );
      retryFiresideAnswers(captured, key);
      await tester.pumpAndSettle();

      expect(repository.answersCalls, 2);
      expect(find.text('data:null:FiresidePick.first'), findsOneWidget);
    },
  );
}
