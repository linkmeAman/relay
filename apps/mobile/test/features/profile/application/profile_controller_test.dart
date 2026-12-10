import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/profile/application/profile_controller.dart';
import 'package:relay/features/profile/data/profile_repository.dart';

import '../../../support/fakes.dart';

ProviderContainer _container(FakeProfileRepository profile) {
  final container = ProviderContainer(
    overrides: [profileRepositoryProvider.overrideWithValue(profile)],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('profile loads the handle and email from me', () async {
    final container = _container(FakeProfileRepository());

    final me = await container.read(profileControllerProvider.future);

    expect(me.userId, 'user-1');
    expect(me.handle, 'alice');
    expect(me.email, 'alice@example.com');
  });

  test('profile surfaces a typed failure', () async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.unauthorized);
    final container = _container(profile);
    container.listen(profileControllerProvider, (previous, next) {});

    await expectLater(
      container.read(profileControllerProvider.future),
      throwsA(
        isA<RelayFailure>().having(
          (f) => f.code,
          'code',
          RelayErrorCode.unauthorized,
        ),
      ),
    );
  });
}
