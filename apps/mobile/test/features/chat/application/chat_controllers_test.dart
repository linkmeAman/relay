import 'dart:async';

import 'package:fake_async/fake_async.dart';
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

/// Opens the chat, as its screen does, and waits until the stored text is there:
/// before that the box takes nothing. [screen] leaves it again.
Future<({ComposerController composer, ProviderSubscription<Object?> screen})>
openComposer(
  ProviderContainer providers, [
  String conversationId = 'c-1',
]) async {
  final provider = composerProvider(conversationId);
  final screen = providers.listen(provider, (_, _) {});
  addTearDown(screen.close);
  await pumpEventQueue();
  return (composer: providers.read(provider.notifier), screen: screen);
}

/// Listens to New chat for the test, so the autoDispose controller lives
/// across awaits like it does under the screen.
NewChatController listenNewChat(ProviderContainer providers) {
  final subscription = providers.listen(newChatProvider, (_, _) {});
  addTearDown(subscription.close);
  return providers.read(newChatProvider.notifier);
}

/// Tracks [future] completion synchronously inside a `fakeAsync` block.
({bool Function() isDone, T Function() value}) track<T>(Future<T> future) {
  var done = false;
  late T result;
  Object? error;
  StackTrace? stackTrace;
  future.then(
    (value) {
      done = true;
      result = value;
    },
    onError: (Object e, StackTrace st) {
      done = true;
      error = e;
      stackTrace = st;
    },
  );
  return (
    isDone: () {
      if (error != null) Error.throwWithStackTrace(error!, stackTrace!);
      return done;
    },
    value: () {
      if (error != null) Error.throwWithStackTrace(error!, stackTrace!);
      expect(done, isTrue, reason: 'expected future to complete in fakeAsync');
      return result;
    },
  );
}

/// Flushes microtasks in [async] and returns the resolved value of [future].
T settle<T>(FakeAsync async, Future<T> future) {
  final tracked = track(future);
  async.flushMicrotasks();
  return tracked.value();
}

void main() {
  group('composer', () {
    // Ported: "composer clears its draft once the message is sent". The draft
    // moved to the screen (design/14 §3.3); the controller now proves the
    // send with its result, and the widget test asserts the clearing.
    test('send resolves SendSucceeded once the message is sent', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final (:composer, screen: _) = await openComposer(providers);

      final result = await composer.send('Hello there');

      expect(result, isA<SendSucceeded>());
      expect(repository.sentTexts, ['Hello there']);
      expect(providers.read(composerProvider('c-1')).sending, isFalse);
    });

    // Ported: "composer keeps the draft and reports a failure".
    test('send reports a failure in its result', () async {
      final repository = FakeChatRepository()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      final providers = container(repository);
      final (:composer, screen: _) = await openComposer(providers);

      final result = await composer.send('Hello there');

      expect(result, isA<SendFailed>());
      expect((result as SendFailed).failure.code, RelayErrorCode.storage);
      expect(providers.read(composerProvider('c-1')).sending, isFalse);
    });

    // Ported: "a blank draft is not sent".
    test('a blank draft is not sent', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final (:composer, screen: _) = await openComposer(providers);

      expect(await composer.send('   '), isA<SendSkipped>());
      expect(repository.sentTexts, isEmpty);
    });

    test('a body over 8192 UTF-8 bytes is not sent', () async {
      final repository = FakeChatRepository();
      final providers = container(repository);
      final (:composer, screen: _) = await openComposer(providers);

      // 4097 two-byte characters are 8194 bytes.
      expect(await composer.send('é' * 4097), isA<SendSkipped>());
      expect(await composer.send('é' * 4096), isA<SendSucceeded>());
      expect(repository.sentTexts, hasLength(1));
    });

    test('sending is true while the engine stores the message', () async {
      final repository = FakeChatRepository()..sendGate = Completer<void>();
      final providers = container(repository);
      final (:composer, screen: _) = await openComposer(providers);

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

      final (:composer, screen: _) = await openComposer(providers);
      final result = await composer.retry('m-1-client');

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
      final (:composer, screen: _) = await openComposer(providers);

      expect(await composer.discard('f-c'), isA<SendSucceeded>());
      expect(repository.discarded, ['f-c']);

      final refused = await composer.discard('s-c');
      expect(refused, isA<SendFailed>());
      expect((refused as SendFailed).failure.code, RelayErrorCode.invalidInput);
    });
  });

  group('unsent text', () {
    test('is kept without a listener until it is emptied', () async {
      final providers = container(FakeChatRepository());
      final composer = composerProvider('c-1');

      final (composer: box, :screen) = await openComposer(providers);
      box.edit('Half a thought');
      screen.close();
      await providers.pump();
      expect(providers.read(composer.exists), isTrue);
      expect(providers.read(composer).text, 'Half a thought');

      providers.read(composer.notifier).edit('');
      await providers.pump();
      expect(providers.read(composer.exists), isFalse);
    });

    test('of only spaces is not kept without a listener', () async {
      final providers = container(FakeChatRepository());
      final composer = composerProvider('c-1');

      final (composer: box, :screen) = await openComposer(providers);
      box.edit('   ');
      screen.close();
      await providers.pump();

      expect(providers.read(composer.exists), isFalse);
    });

    test('is dropped once its send succeeded', () async {
      final repository = FakeChatRepository()..sendGate = Completer<void>();
      final providers = container(repository);
      final composer = composerProvider('c-1');

      final (composer: box, :screen) = await openComposer(providers);
      final pending = box.send('Hello');
      screen.close();
      // Even with an empty field, the running send holds on.
      providers.read(composer.notifier).edit('');
      await providers.pump();
      expect(providers.read(composer).submitted, 'Hello');

      repository.sendGate!.complete();
      expect(await pending, isA<SendSucceeded>());
      await providers.pump();
      expect(providers.read(composer.exists), isFalse);
    });

    test('stays, ready to send again, after a failure', () async {
      final repository = FakeChatRepository()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      final providers = container(repository);
      final composer = composerProvider('c-1');

      final (composer: box, screen: _) = await openComposer(providers);
      await box.send('Hello ');
      await providers.pump();

      expect(providers.read(composer).text, 'Hello ');
      expect(providers.read(composer).sending, isFalse);
    });

    test('hands out a failure once, and none after a new edit', () async {
      final repository = FakeChatRepository()
        ..failures['send'] = const RelayFailure(RelayErrorCode.storage);
      final providers = container(repository);
      final (:composer, screen: _) = await openComposer(providers);

      await composer.send('Hello');
      expect(composer.takeFailure()?.code, RelayErrorCode.storage);
      expect(composer.takeFailure(), isNull);

      await composer.send('Hello');
      composer.edit('Hello you');
      expect(composer.takeFailure(), isNull);
    });

    test('is gone after an invalidation, with its running send', () async {
      final repository = FakeChatRepository()..sendGate = Completer<void>();
      final providers = container(repository);
      final composer = composerProvider('c-1');

      final (composer: box, :screen) = await openComposer(providers);
      final pending = box.send('Hello');
      screen.close();
      providers.invalidate(composerProvider);
      await providers.pump();
      expect(providers.read(composer.exists), isFalse);

      repository.sendGate!.complete();
      expect(await pending, isA<SendSkipped>());
      expect(providers.read(composer.exists), isFalse);
    });

    test('never shows in the text form of its state (SEC-001)', () {
      const state = ComposerState(text: 'Secret', submitted: 'Secret');

      expect('$state', isNot(contains('Secret')));
    });
  });

  group('new chat', () {
    test('waits 400 ms after the last keystroke before looking up', () {
      fakeAsync((async) {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('ali');
        async.elapse(const Duration(milliseconds: 200));
        newChat.query('alice');
        expect(providers.read(newChatProvider), isA<NewChatSearching>());
        async.elapse(const Duration(milliseconds: 200));
        expect(repository.lookups, isEmpty);
        async.elapse(const Duration(milliseconds: 199));
        expect(repository.lookups, isEmpty);

        async.elapse(const Duration(milliseconds: 1));
        expect(repository.lookups, ['alice']);
        final state = providers.read(newChatProvider);
        expect(state, isA<NewChatFound>());
        expect((state as NewChatFound).handle, 'alice');
      });
    });

    test('an empty field is idle and invalid text errors after 400 ms', () {
      fakeAsync((async) {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('A!');
        expect(providers.read(newChatProvider), isA<NewChatTyping>());
        async.elapse(NewChatController.debounce);
        expect(providers.read(newChatProvider), isA<NewChatInvalid>());
        expect(repository.lookups, isEmpty);

        newChat.query('');
        expect(providers.read(newChatProvider), isA<NewChatIdle>());
      });
    });

    test('a stale lookup result is ignored', () {
      fakeAsync((async) {
        final gate = Completer<void>();
        final repository = FakeChatRepository()..lookupGates['alice'] = gate;
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('alice');
        async.elapse(NewChatController.debounce);
        newChat.query('nobody');
        async.elapse(NewChatController.debounce);
        expect(providers.read(newChatProvider), isA<NewChatNotFound>());

        gate.complete();
        async.flushMicrotasks();
        final state = providers.read(newChatProvider);
        expect(state, isA<NewChatNotFound>());
        expect((state as NewChatNotFound).handle, 'nobody');
      });
    });

    // Ported: "new chat reports a missing handle".
    test('reports a missing handle', () {
      fakeAsync((async) {
        final repository = FakeChatRepository();
        final providers = container(repository);

        listenNewChat(providers).query('nobody');
        async.elapse(NewChatController.debounce);

        expect(providers.read(newChatProvider), isA<NewChatNotFound>());
      });
    });

    // Ported from the deleted settings lookup controller (design/12 §6).
    test('surfaces a failure other than not_found', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()
          ..failures['lookup'] = const RelayFailure(RelayErrorCode.network);
        final providers = container(repository);

        listenNewChat(providers).query('alice');
        async.elapse(NewChatController.debounce);
        final state = providers.read(newChatProvider);

        expect(state, isNot(isA<NewChatNotFound>()));
        expect(state, isA<NewChatError>());
        expect((state as NewChatError).failure.code, RelayErrorCode.network);
      });
    });

    test('retry looks the failed handle up again', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()
          ..failures['lookup'] = const RelayFailure(RelayErrorCode.network);
        final providers = container(repository);
        final newChat = listenNewChat(providers);
        newChat.query('alice');
        async.elapse(NewChatController.debounce);

        repository.failures.remove('lookup');
        newChat.retry();
        async.flushMicrotasks();

        expect(repository.lookups, ['alice', 'alice']);
        expect(providers.read(newChatProvider), isA<NewChatFound>());
      });
    });

    // Ported: "new chat blocks chatting with yourself".
    test('blocks chatting with yourself', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()..selfHandles = {'myself'};
        final providers = container(repository);

        listenNewChat(providers).query('myself');
        async.elapse(NewChatController.debounce);

        expect(providers.read(newChatProvider), isA<NewChatSelf>());
      });
    });

    test('open returns the chat id of the found handle', () {
      fakeAsync((async) {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);
        newChat.query('alice');
        async.elapse(NewChatController.debounce);

        expect(settle(async, newChat.open()), 'c-1');
      });
    });

    // Ported: "new chat reports a missing handle" (from opening).
    test('open maps invalid_request to self and not_found to not found', () {
      fakeAsync((async) {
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
          async.elapse(NewChatController.debounce);
          expect(settle(async, newChat.open()), isNull, reason: code.wire);
          expect(providers.read(newChatProvider), expected, reason: code.wire);
        }
      });
    });

    test('open during debounce runs the lookup immediately and opens', () {
      fakeAsync((async) {
        final repository = FakeChatRepository();
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('alice');
        expect(repository.lookups, isEmpty);

        expect(settle(async, newChat.open()), 'c-1');
        expect(repository.lookups, ['alice']);
      });
    });

    test('open during an in-flight lookup awaits it and opens once', () {
      fakeAsync((async) {
        final gate = Completer<void>();
        final repository = FakeChatRepository()..lookupGates['alice'] = gate;
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('alice');
        async.elapse(NewChatController.debounce);
        expect(repository.lookups, ['alice']);

        final pending = track(newChat.open());
        async.flushMicrotasks();
        expect(pending.isDone(), isFalse);

        gate.complete();
        async.flushMicrotasks();
        expect(pending.value(), 'c-1');
        expect(repository.lookups, ['alice']);
      });
    });

    test('editing while openDirect is pending does not discard the open', () {
      fakeAsync((async) {
        final gate = Completer<void>();
        final repository = _GatedOpenChatRepository(gate);
        final providers = container(repository);
        final newChat = listenNewChat(providers);

        newChat.query('alice');
        async.elapse(NewChatController.debounce);
        final pending = track(newChat.open());
        async.flushMicrotasks();
        newChat.query('bob');

        gate.complete();
        async.flushMicrotasks();
        expect(pending.value(), 'c-1');
      });
    });
  });

  group('connection status', () {
    test('reports not live only after two seconds', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()
          ..phase = ConnectionPhase.offline;
        final providers = container(repository);
        final subscription = providers.listen(
          connectionStatusProvider,
          (_, _) {},
        );
        addTearDown(subscription.close);
        async.flushMicrotasks();

        var status = providers.read(connectionStatusProvider);
        expect(status.phase, ChatConnection.offline);
        expect(status.notLiveFor, Duration.zero);

        async.elapse(ConnectionStatus.bannerThreshold);
        status = providers.read(connectionStatusProvider);
        expect(status.notLiveFor, ConnectionStatus.bannerThreshold);

        repository.setPhase(ConnectionPhase.updateRequired);
        async.flushMicrotasks();
        expect(
          providers.read(connectionStatusProvider).phase,
          ChatConnection.offline,
        );

        repository.setPhase(ConnectionPhase.live);
        async.flushMicrotasks();
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(),
        );
      });
    });

    test('a second account waits its own two seconds', () {
      fakeAsync((async) {
        var repository = FakeChatRepository()..phase = ConnectionPhase.offline;
        final providers = ProviderContainer(
          overrides: [chatRepositoryProvider.overrideWith((_) => repository)],
        );
        addTearDown(providers.dispose);
        providers.listen(connectionStatusProvider, (_, _) {});
        async.elapse(const Duration(seconds: 1));
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(phase: ChatConnection.offline),
        );

        repository = FakeChatRepository()..phase = ConnectionPhase.offline;
        providers.invalidate(chatRepositoryProvider);
        async.elapse(const Duration(milliseconds: 1500));
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(phase: ChatConnection.offline),
        );
        async.elapse(ConnectionStatus.bannerThreshold);
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(
            phase: ChatConnection.offline,
            notLiveFor: ConnectionStatus.bannerThreshold,
          ),
        );
      });
    });

    test('keeps a server-update resync apart from updating (ADR-029)', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()
          ..phase = ConnectionPhase.serverUpdateNeeded;
        final providers = container(repository);
        final subscription = providers.listen(
          connectionStatusProvider,
          (_, _) {},
        );
        addTearDown(subscription.close);
        async.flushMicrotasks();

        expect(
          providers.read(connectionStatusProvider).phase,
          ChatConnection.serverUpdateNeeded,
        );
      });
    });

    // ADR-040: replaced is its own phase until the user reconnects; the
    // reconnect action goes to the repository and nothing else restarts it.
    test('keeps replaced until the user reconnects', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()
          ..phase = ConnectionPhase.replaced;
        final providers = container(repository);
        final subscription = providers.listen(
          connectionStatusProvider,
          (_, _) {},
        );
        addTearDown(subscription.close);
        async.flushMicrotasks();

        expect(
          providers.read(connectionStatusProvider).phase,
          ChatConnection.replaced,
        );
        async.elapse(ConnectionStatus.bannerThreshold);
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(
            phase: ChatConnection.replaced,
            notLiveFor: ConnectionStatus.bannerThreshold,
          ),
        );
        expect(repository.reconnectCalls, 0);

        unawaited(
          providers.read(connectionStatusProvider.notifier).reconnect(),
        );
        async.flushMicrotasks();
        expect(repository.reconnectCalls, 1);

        repository.setPhase(ConnectionPhase.live);
        async.flushMicrotasks();
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(),
        );
      });
    });

    // ADR-042, UID-023: connection-failed is its own phase until the user
    // retries; the retry goes to the repository and nothing else restarts it.
    test('keeps connection failed until the user retries', () {
      fakeAsync((async) {
        final repository = FakeChatRepository()
          ..phase = ConnectionPhase.connectionFailed;
        final providers = container(repository);
        final subscription = providers.listen(
          connectionStatusProvider,
          (_, _) {},
        );
        addTearDown(subscription.close);
        async.flushMicrotasks();

        expect(
          providers.read(connectionStatusProvider).phase,
          ChatConnection.connectionFailed,
        );
        async.elapse(const Duration(minutes: 5));
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(
            phase: ChatConnection.connectionFailed,
            notLiveFor: ConnectionStatus.bannerThreshold,
          ),
        );
        expect(repository.reconnectCalls, 0, reason: 'no timer retries');

        unawaited(
          providers.read(connectionStatusProvider.notifier).reconnect(),
        );
        async.flushMicrotasks();
        expect(repository.reconnectCalls, 1);

        repository.setPhase(ConnectionPhase.live);
        async.flushMicrotasks();
        expect(
          providers.read(connectionStatusProvider),
          const ConnectionStatus(),
        );
      });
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

  group('storage recovery notice (F11)', () {
    test('stays null when opened cleanly or unimplemented', () async {
      for (final unimplemented in [false, true]) {
        final repository = FakeChatRepository()..unimplemented = unimplemented;
        final providers = container(repository);
        final sub = providers.listen(storageRecoveryProvider, (_, _) {});
        addTearDown(sub.close);
        await pumpEventQueue();
        expect(providers.read(storageRecoveryProvider), isNull);
      }
    });

    test('surfaces recovery once and dismisses cleanly', () async {
      final repository = FakeChatRepository()
        ..outcome = const StorageOpenOutcome(
          recovered: true,
          pendingRestored: 1,
          pendingLost: 2,
        );
      final providers = container(repository);
      final sub = providers.listen(storageRecoveryProvider, (_, _) {});
      addTearDown(sub.close);
      await pumpEventQueue();

      expect(
        providers.read(storageRecoveryProvider),
        const StorageOpenOutcome(
          recovered: true,
          pendingRestored: 1,
          pendingLost: 2,
        ),
      );

      providers.read(storageRecoveryProvider.notifier).dismiss();
      expect(providers.read(storageRecoveryProvider), isNull);
      expect(repository.dismissRecoveryCalls, 1);

      // Re-opening the screen in the same session does not re-show it.
      final second = container(repository);
      final sub2 = second.listen(storageRecoveryProvider, (_, _) {});
      addTearDown(sub2.close);
      await pumpEventQueue();
      expect(second.read(storageRecoveryProvider), isNull);
    });

    test(
      'ignores stale openOutcome from an earlier repository build',
      () async {
        final gateA = Completer<StorageOpenOutcome>();
        final gateB = Completer<StorageOpenOutcome>();
        final repoA = _DelayedOutcomeChatRepository(gateA);
        final repoB = _DelayedOutcomeChatRepository(gateB);
        final providers = ProviderContainer(
          overrides: [
            chatRepositoryProvider.overrideWith((ref) {
              return switch (ref.watch(_testAccountProvider)) {
                'A' => repoA,
                _ => repoB,
              };
            }),
          ],
        );
        addTearDown(providers.dispose);

        final sub = providers.listen(storageRecoveryProvider, (_, _) {});
        addTearDown(sub.close);
        expect(providers.read(storageRecoveryProvider), isNull);

        // Rebuild onto account B while A's openOutcome is still in flight.
        providers.read(_testAccountProvider.notifier).select('B');
        expect(providers.read(storageRecoveryProvider), isNull);

        // B finishes first with its own notice; A finishing later must not
        // overwrite B's notice.
        const outcomeB = StorageOpenOutcome(
          recovered: true,
          pendingRestored: 5,
          pendingLost: 0,
        );
        gateB.complete(outcomeB);
        await pumpEventQueue();
        expect(providers.read(storageRecoveryProvider), outcomeB);

        gateA.complete(
          const StorageOpenOutcome(
            recovered: true,
            pendingRestored: 1,
            pendingLost: 2,
          ),
        );
        await pumpEventQueue();
        expect(providers.read(storageRecoveryProvider), outcomeB);
      },
    );

    test('ignores stale recovered openOutcome when rebuilt repository opens cleanly', () async {
      final gateA = Completer<StorageOpenOutcome>();
      final gateB = Completer<StorageOpenOutcome>();
      final providers = ProviderContainer(
        overrides: [
          chatRepositoryProvider.overrideWith((ref) {
            return switch (ref.watch(_testAccountProvider)) {
              'A' => _DelayedOutcomeChatRepository(gateA),
              _ => _DelayedOutcomeChatRepository(gateB),
            };
          }),
        ],
      );
      addTearDown(providers.dispose);

      final sub = providers.listen(storageRecoveryProvider, (_, _) {});
      addTearDown(sub.close);

      providers.read(_testAccountProvider.notifier).select('B');
      gateB.complete(const StorageOpenOutcome.opened());
      await pumpEventQueue();
      expect(providers.read(storageRecoveryProvider), isNull);

      gateA.complete(
        const StorageOpenOutcome(
          recovered: true,
          pendingRestored: 1,
          pendingLost: 2,
        ),
      );
      await pumpEventQueue();
      expect(providers.read(storageRecoveryProvider), isNull);
    });

    test(
      'delayed openOutcome completing after dismiss stays dismissed',
      () async {
        final gate = Completer<StorageOpenOutcome>();
        final repo = _DelayedOutcomeChatRepository(gate);
        final providers = container(repo);
        final sub = providers.listen(storageRecoveryProvider, (_, _) {});
        addTearDown(sub.close);

        providers.read(storageRecoveryProvider.notifier).dismiss();
        gate.complete(
          const StorageOpenOutcome(
            recovered: true,
            pendingRestored: 2,
            pendingLost: 1,
          ),
        );
        await pumpEventQueue();

        expect(providers.read(storageRecoveryProvider), isNull);
        expect(repo.dismissRecoveryCalls, 1);
      },
    );

    test('delayed openOutcome completing after disposal is ignored', () async {
      final gate = Completer<StorageOpenOutcome>();
      final providers = ProviderContainer(
        overrides: [
          chatRepositoryProvider.overrideWithValue(
            _DelayedOutcomeChatRepository(gate),
          ),
        ],
      );
      final sub = providers.listen(storageRecoveryProvider, (_, _) {});
      sub.close();
      providers.dispose();

      gate.complete(
        const StorageOpenOutcome(
          recovered: true,
          pendingRestored: 1,
          pendingLost: 0,
        ),
      );
      await pumpEventQueue();
    });
  });
}

final _testAccountProvider = NotifierProvider<_TestAccountNotifier, String>(
  _TestAccountNotifier.new,
);

class _TestAccountNotifier extends Notifier<String> {
  @override
  String build() => 'A';

  void select(String account) => state = account;
}

class _DelayedOutcomeChatRepository extends FakeChatRepository {
  _DelayedOutcomeChatRepository(this.gate);

  final Completer<StorageOpenOutcome> gate;

  @override
  Future<StorageOpenOutcome> openOutcome() => gate.future;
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
