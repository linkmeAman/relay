import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';

import '../../../support/chat_fakes.dart';

ProviderContainer container(FakeChatRepository repository) {
  final result = ProviderContainer(
    overrides: [chatRepositoryProvider.overrideWithValue(repository)],
  );
  addTearDown(result.dispose);
  return result;
}

void main() {
  test('composer clears its draft once the message is sent', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);
    final composer = providers.read(composerProvider('c-1').notifier);

    composer.setDraft('Hello there');
    expect(providers.read(composerProvider('c-1')).draft, 'Hello there');

    await composer.send();

    expect(providers.read(composerProvider('c-1')).draft, isEmpty);
    expect(repository.sentTexts, ['Hello there']);
  });

  test('composer keeps the draft and reports a failure', () async {
    final repository = FakeChatRepository()
      ..failures['send'] = const RelayFailure(RelayErrorCode.network);
    final providers = container(repository);
    final composer = providers.read(composerProvider('c-1').notifier);

    composer.setDraft('Hello there');
    await composer.send();

    final state = providers.read(composerProvider('c-1'));
    expect(state.failure?.code, RelayErrorCode.network);
    expect(state.draft, 'Hello there');
    expect(state.sending, isFalse);
  });

  test('a blank draft is not sent', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);
    final composer = providers.read(composerProvider('c-1').notifier);

    composer.setDraft('   ');
    await composer.send();

    expect(repository.sentTexts, isEmpty);
  });

  test('retry asks the repository for the same client message', () async {
    final repository = FakeChatRepository();
    final providers = container(repository);

    await providers.read(composerProvider('c-1').notifier).retry('m-1-client');

    expect(repository.retryCalls, 1);
    expect(
      (repository.messages['c-1'] ?? const <ChatMessage>[]).first.status,
      ChatMessageStatus.sent,
    );
  });

  test('new chat reports a missing handle', () async {
    final repository = FakeChatRepository()
      ..failures['open'] = const RelayFailure(RelayErrorCode.notFound);
    final providers = container(repository);

    final result = await providers
        .read(newChatProvider.notifier)
        .open('nobody');

    expect(result, isNull);
    expect(providers.read(newChatProvider).notFound, isTrue);
  });

  // Ported from the deleted settings lookup controller (design/12 §6).
  test('new chat surfaces a failure other than not_found', () async {
    final repository = FakeChatRepository()
      ..failures['open'] = const RelayFailure(RelayErrorCode.network);
    final providers = container(repository);

    final result = await providers.read(newChatProvider.notifier).open('alice');
    final state = providers.read(newChatProvider);

    expect(result, isNull);
    expect(state.notFound, isFalse);
    expect(state.failure?.code, RelayErrorCode.network);
  });

  test('new chat blocks chatting with yourself', () async {
    final repository = FakeChatRepository()..selfHandles = {'me'};
    final providers = container(repository);

    final result = await providers.read(newChatProvider.notifier).open('me');

    expect(result, isNull);
    expect(providers.read(newChatProvider).isSelf, isTrue);
  });

  test('conversations provider surfaces the unavailable engine', () async {
    final repository = FakeChatRepository()..unimplemented = true;
    final providers = container(repository);

    final subscription = providers.listen(conversationsProvider, (_, _) {});
    addTearDown(subscription.close);
    await Future<void>.delayed(Duration.zero);

    expect(
      providers.read(conversationsProvider).error,
      isA<UnimplementedError>(),
    );
  });
}
