import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/update_required_provider.dart';
import 'package:relay/features/chat/data/chat_repository.dart';

import '../support/chat_fakes.dart';

ProviderContainer container(FakeChatRepository repository) {
  final result = ProviderContainer(
    overrides: [chatRepositoryProvider.overrideWithValue(repository)],
  );
  addTearDown(result.dispose);
  return result;
}

void main() {
  test('the flag latches when the engine asks for an update', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);

    expect(providers.read(updateRequiredProvider), isFalse);

    repository.setPhase(ConnectionPhase.updateRequired);
    await pumpEventQueue();
    expect(providers.read(updateRequiredProvider), isTrue);

    // The app stays blocked even if the engine reports another phase later.
    repository.setPhase(ConnectionPhase.offline);
    await pumpEventQueue();
    expect(providers.read(updateRequiredProvider), isTrue);
  });

  test('the flag stays clear for every other phase', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);

    for (final phase in [
      ConnectionPhase.connecting,
      ConnectionPhase.updating,
      ConnectionPhase.offline,
      ConnectionPhase.live,
    ]) {
      repository.setPhase(phase);
      await pumpEventQueue();
      expect(providers.read(updateRequiredProvider), isFalse);
    }
  });

  // ADR-040: a replaced connection is not an outdated build.
  test('a replaced connection never sets the flag', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);

    repository.setPhase(ConnectionPhase.replaced);
    await pumpEventQueue();
    expect(providers.read(updateRequiredProvider), isFalse);
  });

  // ADR-042: a failed connection is not an outdated build.
  test('a failed connection never sets the flag', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);

    repository.setPhase(ConnectionPhase.connectionFailed);
    await pumpEventQueue();
    expect(providers.read(updateRequiredProvider), isFalse);
  });

  test('an engine that is not wired never asks for an update', () {
    final providers = ProviderContainer();
    addTearDown(providers.dispose);

    expect(providers.read(updateRequiredProvider), isFalse);
  });
}
