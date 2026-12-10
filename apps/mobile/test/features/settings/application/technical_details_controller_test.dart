import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/application/technical_details_controller.dart';
import 'package:relay/features/settings/data/settings_repository.dart';

import '../../../support/fakes.dart';

ProviderContainer _container(FakeSettingsRepository settings) {
  final container = ProviderContainer(
    overrides: [settingsRepositoryProvider.overrideWithValue(settings)],
  );
  addTearDown(container.dispose);
  return container;
}

void main() {
  test('technical details load the identity', () async {
    final container = _container(FakeSettingsRepository());

    final details = await container.read(
      technicalDetailsControllerProvider.future,
    );

    expect(details.userId, 'user-1');
    expect(details.deviceId, 'device-1');
    expect(details.sessionId, 'session-1');
  });

  test('technical details surface a typed failure', () async {
    final settings = FakeSettingsRepository()
      ..failure = failure(RelayErrorCode.unauthorized);
    final container = _container(settings);
    container.listen(technicalDetailsControllerProvider, (previous, next) {});

    await expectLater(
      container.read(technicalDetailsControllerProvider.future),
      throwsA(isA<RelayFailure>()),
    );
  });
}
