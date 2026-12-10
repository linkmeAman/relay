import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/application/new_chat_controller.dart';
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

/// Listens to New chat for the test, so the autoDispose controller lives
/// across awaits like it does under the screen.
NewChatController listenNewChat(ProviderContainer providers) {
  final subscription = providers.listen(newChatProvider, (_, _) {});
  addTearDown(subscription.close);
  return providers.read(newChatProvider.notifier);
}

/// Past the 400 ms New chat debounce.
Future<void> afterDebounce() =>
    Future<void>.delayed(const Duration(milliseconds: 450));

void main() {
  group('composer', () {
    // Ported: "composer clears its draft once the message is sent". The draft
    // moved to the screen (design/14 §3.3); the controller now proves the
    // send with its result, and the widget test asserts the clearing.
    test('send resolves SendSucceeded once the message is sent', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final composer = providers.read(composerProvider('c-1').notifier);

      final result = await composer.send('Hello there');

      expect(result, isA<SendSucceeded>());
      expect(repository.sentTexts, ['Hello there']);
      expect(providers.read(composerProvider('c-1')).sending, isFalse);
    });

    // Ported: "composer keeps the draft and reports a failure".
    test('send reports a failure in its result', () async {
      final repository = FakeChatRepository()
        ..failures['send'] = const RelayFailure(RelayErrorCode.network);
      final providers = container(repository);
      final composer = providers.read(composerProvider('c-1').notifier);

      final result = await composer.send('Hello there');

      expect(result, isA<SendFailed>());
      expect((result as SendFailed).failure.code, RelayErrorCode.network);
      expect(providers.read(composerProvider('c-1')).sending, isFalse);
    });

    // Ported: "a blank draft is not sent".
    test('a blank draft is not sent', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final composer = providers.read(composerProvider('c-1').notifier);

      expect(await composer.send('   '), isA<SendSkipped>());
      expect(repository.sentTexts, isEmpty);
    });

    test('a body over 8192 UTF-8 bytes is not sent', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final composer = providers.read(composerProvider('c-1').notifier);

      // 4097 two-byte characters are 8194 bytes.
      expect(await composer.send('é' * 4097), isA<SendSkipped>());
      expect(await composer.send('é' * 4096), isA<SendSucceeded>());
      expect(repository.sentTexts, hasLength(1));
    });

    test('sending is true while the engine stores the message', () async {
      final repository = FakeChatRepository()..sendGate = Completer<void>();
      final providers = container(repository);
      final composer = providers.read(composerProvider('c-1').notifier);

      final pending = composer.send('Hello');
      expect(providers.read(composerProvider('c-1')).sending, isTrue);
      expect(await composer.send('Again'), isA<SendSkipped>());

      repository.sendGate!.complete();
      expect(await pending, isA<SendSucceeded>());
    });

    // Ported: "retry asks the repository for the same client message".
    test('retry asks the repository for the same client message', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);

      final result = await providers
          .read(composerProvider('c-1').notifier)
          .retry('m-1-client');

      expect(result, isA<SendSucceeded>());
      expect(repository.retryCalls, 1);
      expect(
        (repository.messages['c-1'] ?? const <ChatMessage>[]).first.status,
        ChatMessageStatus.sent,
      );
    });

    test('discard deletes a failed send and reports a refusal', () async {
      final repository = FakeChatRepository()
        ..messages = {
          'c-1': [
            message(id: 'f', clientId: 'f-c', status: ChatMessageStatus.failed),
            message(id: 's', clientId: 's-c'),
          ],
        };
      final providers = container(repository);
      final composer = providers.read(composerProvider('c-1').notifier);

      expect(await composer.discard('f-c'), isA<SendSucceeded>());
      expect(repository.discarded, ['f-c']);

      final refused = await composer.discard('s-c');
      expect(refused, isA<SendFailed>());
      expect((refused as SendFailed).failure.code, RelayErrorCode.invalidInput);
    });
  });

  group('new chat', () {
    test('waits 400 ms after the last keystroke before looking up', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final newChat = listenNewChat(providers);

      newChat.query('ali');
      await Future<void>.delayed(const Duration(milliseconds: 200));
      newChat.query('alice');
      expect(providers.read(newChatProvider), isA<NewChatSearching>());
      await Future<void>.delayed(const Duration(milliseconds: 200));
      expect(repository.lookups, isEmpty);

      await afterDebounce();
      expect(repository.lookups, ['alice']);
      final state = providers.read(newChatProvider);
      expect(state, isA<NewChatFound>());
      expect((state as NewChatFound).handle, 'alice');
    });

    test(
      'an empty field is idle and invalid text errors after 400 ms',
      () async {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('A!');
        expect(providers.read(newChatProvider), isA<NewChatTyping>());
        await afterDebounce();
        expect(providers.read(newChatProvider), isA<NewChatInvalid>());
        expect(repository.lookups, isEmpty);

        newChat.query('');
        expect(providers.read(newChatProvider), isA<NewChatIdle>());
      },
    );

    test('a stale lookup result is ignored', () async {
      final gate = Completer<void>();
      final repository = FakeChatRepository()..lookupGates['alice'] = gate;
      final providers = container(repository);
      final newChat = listenNewChat(providers);

      newChat.query('alice');
      await afterDebounce();
      newChat.query('nobody');
      await afterDebounce();
      expect(providers.read(newChatProvider), isA<NewChatNotFound>());

      gate.complete();
      await pumpEventQueue();
      final state = providers.read(newChatProvider);
      expect(state, isA<NewChatNotFound>());
      expect((state as NewChatNotFound).handle, 'nobody');
    });

    // Ported: "new chat reports a missing handle".
    test('reports a missing handle', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);

      listenNewChat(providers).query('nobody');
      await afterDebounce();

      expect(providers.read(newChatProvider), isA<NewChatNotFound>());
    });

    // Ported from the deleted settings lookup controller (design/12 §6).
    test('surfaces a failure other than not_found', () async {
      final repository = FakeChatRepository()
        ..failures['lookup'] = const RelayFailure(RelayErrorCode.network);
      final providers = container(repository);

      listenNewChat(providers).query('alice');
      await afterDebounce();
      final state = providers.read(newChatProvider);

      expect(state, isNot(isA<NewChatNotFound>()));
      expect(state, isA<NewChatError>());
      expect((state as NewChatError).failure.code, RelayErrorCode.network);
    });

    test('retry looks the failed handle up again', () async {
      final repository = FakeChatRepository()
        ..failures['lookup'] = const RelayFailure(RelayErrorCode.network);
      final providers = container(repository);
      final newChat = listenNewChat(providers);
      newChat.query('alice');
      await afterDebounce();

      repository.failures.remove('lookup');
      newChat.retry();
      await pumpEventQueue();

      expect(repository.lookups, ['alice', 'alice']);
      expect(providers.read(newChatProvider), isA<NewChatFound>());
    });

    // Ported: "new chat blocks chatting with yourself".
    test('blocks chatting with yourself', () async {
      final repository = FakeChatRepository()..selfHandles = {'myself'};
      final providers = container(repository);

      listenNewChat(providers).query('myself');
      await afterDebounce();

      expect(providers.read(newChatProvider), isA<NewChatSelf>());
    });

    test('open returns the chat id of the found handle', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final newChat = listenNewChat(providers);
      newChat.query('alice');
      await afterDebounce();

      expect(await newChat.open(), 'c-1');
    });

    // Ported: "new chat reports a missing handle" (from opening).
    test(
      'open maps invalid_request to self and not_found to not found',
      () async {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        for (final (code, expected) in [
          (RelayErrorCode.invalidRequest, isA<NewChatSelf>()),
          (RelayErrorCode.notFound, isA<NewChatNotFound>()),
          (RelayErrorCode.network, isA<NewChatError>()),
        ]) {
          repository.failures['open'] = RelayFailure(code);
          newChat.query('alice');
          await afterDebounce();
          expect(await newChat.open(), isNull);
          expect(providers.read(newChatProvider), expected, reason: code.wire);
        }
      },
    );

    test(
      'open during debounce runs the lookup immediately and opens',
      () async {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('alice');
        expect(repository.lookups, isEmpty);

        expect(await newChat.open(), 'c-1');
        expect(repository.lookups, ['alice']);
      },
    );

    test('open during an in-flight lookup awaits it and opens once', () async {
      final gate = Completer<void>();
      final repository = FakeChatRepository()..lookupGates['alice'] = gate;
      final providers = container(repository);
      final newChat = listenNewChat(providers);

      newChat.query('alice');
      await afterDebounce();
      expect(repository.lookups, ['alice']);

      final pending = newChat.open();
      gate.complete();
      expect(await pending, 'c-1');
      expect(repository.lookups, ['alice']);
    });

    test(
      'editing while openDirect is pending does not discard the open',
      () async {
        final gate = Completer<void>();
        final repository = _GatedOpenChatRepository(gate);
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('alice');
        await afterDebounce();
        final pending = newChat.open();
        newChat.query('bob');

        gate.complete();
        expect(await pending, 'c-1');
      },
    );
  });

  group('connection status', () {
    test('reports not live only after two seconds', () async {
      final repository = FakeChatRepository()..phase = ConnectionPhase.offline;
      final providers = container(repository);
      final subscription = providers.listen(
        connectionStatusProvider,
        (_, _) {},
      );
      addTearDown(subscription.close);
      await pumpEventQueue();

      var status = providers.read(connectionStatusProvider);
      expect(status.phase, ChatConnection.offline);
      expect(status.notLiveFor, Duration.zero);

      await Future<void>.delayed(const Duration(milliseconds: 2050));
      status = providers.read(connectionStatusProvider);
      expect(status.notLiveFor, ConnectionStatus.bannerThreshold);

      repository.setPhase(ConnectionPhase.updateRequired);
      await pumpEventQueue();
      expect(
        providers.read(connectionStatusProvider).phase,
        ChatConnection.offline,
      );

      repository.setPhase(ConnectionPhase.live);
      await pumpEventQueue();
      expect(
        providers.read(connectionStatusProvider),
        const ConnectionStatus(),
      );
    });
  });

  test('my handle comes from the repository and follows changes', () async {
    final repository = FakeChatRepository()..myHandle = null;
    final providers = container(repository);
    final subscription = providers.listen(myHandleProvider, (_, _) {});
    addTearDown(subscription.close);
    await pumpEventQueue();
    expect(providers.read(myHandleProvider).value, isNull);

    repository.setMyHandle('asha');
    await pumpEventQueue();
    expect(providers.read(myHandleProvider).value, 'asha');
  });

  // Ported unchanged.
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

  test('conversation items map the ADR-032 preview fields', () async {
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(
          kind: PreviewKind.self,
          state: PreviewState.failed,
          unread: 3,
          lastRead: 9,
        ),
      ];
    final providers = container(repository);
    final subscription = providers.listen(conversationsProvider, (_, _) {});
    addTearDown(subscription.close);
    await pumpEventQueue();

    final item = providers.read(conversationsProvider).value!.single;
    expect(item.previewKind, ChatPreviewKind.self);
    expect(item.previewState, ChatPreviewState.failed);
    expect(item.unreadCount, 3);
    expect(item.lastReadSequence, 9);
  });
}

class _GatedOpenChatRepository extends FakeChatRepository {
  _GatedOpenChatRepository(this.openGate);

  final Completer<void> openGate;

  @override
  Future<ConversationSummary> openDirect(String handle) async {
    await openGate.future;
    return super.openDirect(handle);
  }
}
