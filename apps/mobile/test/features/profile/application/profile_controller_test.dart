import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/profile/application/profile_controller.dart';
import 'package:relay/features/profile/application/profile_state.dart';
import 'package:relay/features/profile/data/profile_models.dart';
import 'package:relay/features/profile/data/profile_repository.dart';

import '../../../support/fakes.dart';

const _saved = Me(
  userId: 'user-1',
  handle: 'alice_saved',
  email: 'saved@example.com',
);

/// Starts the controller and records every state it goes through.
(ProviderContainer, List<ProfileState>) _start(FakeProfileRepository profile) {
  final container = ProviderContainer.test(
    overrides: [profileRepositoryProvider.overrideWithValue(profile)],
  );
  final states = <ProfileState>[];
  container.listen(
    profileControllerProvider,
    (previous, next) => states.add(next),
    fireImmediately: true,
  );
  return (container, states);
}

void main() {
  test('profile loads the handle and email from me', () async {
    final (_, states) = _start(FakeProfileRepository());
    await pumpEventQueue();

    expect(states, [isA<ProfileLoading>(), isA<ProfileFresh>()]);
    final me = (states.last as ProfileFresh).me;
    expect(me.userId, 'user-1');
    expect(me.handle, 'alice');
    expect(me.email, 'alice@example.com');
  });

  test('saved details come first, then the server answer', () async {
    final (_, states) = _start(FakeProfileRepository()..saved = _saved);
    await pumpEventQueue();

    expect(states, [
      isA<ProfileLoading>(),
      isA<ProfileRefreshing>()
          .having((s) => s.me, 'me', same(_saved))
          .having((s) => s.lastFailure, 'lastFailure', isNull),
      isA<ProfileFresh>().having((s) => s.me.handle, 'handle', 'alice'),
    ]);
  });

  test('a failed refresh keeps the saved details and the failure', () async {
    final (_, states) = _start(
      FakeProfileRepository()
        ..saved = _saved
        ..failure = failure(RelayErrorCode.network),
    );
    await pumpEventQueue();

    expect(
      states.last,
      isA<ProfileRefreshFailed>()
          .having((s) => s.me, 'me', same(_saved))
          .having((s) => s.failure.code, 'code', RelayErrorCode.network),
    );
  });

  for (final code in [
    RelayErrorCode.unauthorized,
    RelayErrorCode.tokenReused,
    RelayErrorCode.notSignedIn,
  ]) {
    test('${code.wire} drops the saved details', () async {
      final (_, states) = _start(
        FakeProfileRepository()
          ..saved = _saved
          ..failure = failure(code),
      );
      await pumpEventQueue();

      expect(
        states.last,
        isA<ProfileUnavailable>().having((s) => s.failure.code, 'code', code),
      );
    });
  }

  test('profile surfaces a typed failure', () async {
    final (_, states) = _start(
      FakeProfileRepository()..failure = failure(RelayErrorCode.unauthorized),
    );
    await pumpEventQueue();

    expect(states, [
      isA<ProfileLoading>(),
      isA<ProfileUnavailable>().having(
        (s) => s.failure.code,
        'code',
        RelayErrorCode.unauthorized,
      ),
    ]);
  });

  for (final code in [
    RelayErrorCode.chatNotConfigured,
    RelayErrorCode.storage,
  ]) {
    test('a saved read failing with ${code.wire} is nothing saved', () async {
      final profile = FakeProfileRepository()
        ..savedFailure = failure(code)
        ..failure = failure(RelayErrorCode.network);
      final (_, states) = _start(profile);
      await pumpEventQueue();

      expect(profile.meCalls, 1);
      expect(states, [
        isA<ProfileLoading>(),
        isA<ProfileUnavailable>().having(
          (s) => s.failure.code,
          'code',
          RelayErrorCode.network,
        ),
      ]);
    });
  }

  test('a retry without saved details loads again', () async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.network);
    final (container, states) = _start(profile);
    await pumpEventQueue();
    states.clear();

    profile.failure = null;
    container.read(profileControllerProvider.notifier).retry();
    await pumpEventQueue();

    expect(states, [isA<ProfileLoading>(), isA<ProfileFresh>()]);
  });

  test('a second retry waits for the first', () async {
    final profile = FakeProfileRepository()
      ..saved = _saved
      ..failure = failure(RelayErrorCode.network);
    final (container, states) = _start(profile);
    await pumpEventQueue();

    profile.gate = Completer<void>();
    final controller = container.read(profileControllerProvider.notifier)
      ..retry()
      ..retry();
    await pumpEventQueue();
    expect(profile.meCalls, 2);
    expect(
      states.last,
      isA<ProfileRefreshing>().having(
        (s) => s.lastFailure?.code,
        'lastFailure',
        RelayErrorCode.network,
      ),
    );

    profile.failure = null;
    profile.gate!.complete();
    await pumpEventQueue();
    expect(states.last, isA<ProfileFresh>());
    controller.retry();
    expect(profile.meCalls, 2);
  });

  test('an answer after the screen closed changes nothing', () async {
    final profile = FakeProfileRepository()..gate = Completer<void>();
    final container = ProviderContainer.test(
      overrides: [profileRepositoryProvider.overrideWithValue(profile)],
    );
    container.listen(profileControllerProvider, (previous, next) {}).close();
    await pumpEventQueue();

    profile.gate!.complete();
    await pumpEventQueue();
    // Nothing was kept, so opening the screen again starts over.
    expect(container.read(profileControllerProvider), isA<ProfileLoading>());
  });
}
