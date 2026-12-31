import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/application/saved_messages_providers.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';

import '../../../support/saved_messages_fake.dart';
import '../../../support/chat_fakes.dart';

final _account = NotifierProvider<_Account, bool>(_Account.new);

class _Account extends Notifier<bool> {
  @override
  bool build() => false;

  void change() => state = true;
}

class _Reads extends FakeSavedMessagesRepository {
  final reads = <Completer<SavedMessages>>[];

  @override
  Future<SavedMessages> savedMessages({String? conversationId, String? query}) {
    final read = Completer<SavedMessages>();
    reads.add(read);
    return read.future;
  }
}

SavedMessage _item(String id, String chat, String text) => SavedMessage(
  messageId: id,
  conversationId: chat,
  senderIsMe: false,
  text: text,
  sentAt: DateTime.utc(2026),
  savedAt: DateTime.utc(2026),
);

SavedMessages _result(String id) =>
    SavedMessages(items: [_item(id, 'chat', id)], unavailable: const []);

void main() {
  test('opened history maps and loader resets with account', () async {
    final old = FakeChatRepository();
    final next = FakeChatRepository();
    final saved = FakeSavedMessagesRepository()
      ..history['m-1'] = MessageWindow([
        message(id: 'm-1', sequence: 1, saved: true),
      ]);
    final container = ProviderContainer(
      overrides: [
        chatRepositoryProvider.overrideWith(
          (ref) => ref.watch(_account) ? next : old,
        ),
        savedMessagesRepositoryProvider.overrideWithValue(saved),
      ],
    );
    addTearDown(container.dispose);
    addTearDown(saved.changes.close);
    container.listen(savedMessageLoaderProvider, (_, _) {});
    final loader = container.read(savedMessageLoaderProvider);
    final messages = await loader.messagesBackTo('c-1', 'm-1');
    final item = messages!.single;
    expect(item.id, 'm-1');
    expect(item.saved, isTrue);
    expect(await loader.messagesBackTo('c-1', 'missing'), isNull);
    container.read(_account.notifier).change();
    expect(container.read(savedMessageLoaderProvider), isNot(same(loader)));
  });

  test('saved messages entries are available by default', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    expect(container.read(savedMessagesAvailableProvider), isTrue);
  });

  test('a second save while the first is running is ignored', () async {
    final repository = FakeSavedMessagesRepository()
      ..saveGate = Completer<void>();
    final container = ProviderContainer(
      overrides: [
        savedMessagesRepositoryProvider.overrideWithValue(repository),
      ],
    );
    addTearDown(container.dispose);
    addTearDown(repository.changes.close);
    container.listen(savedMessageActionsProvider, (_, _) {});
    final actions = container.read(savedMessageActionsProvider.notifier);
    final first = actions.save('chat', 'message');
    expect(await actions.save('chat', 'message'), isNull);
    expect(repository.saveCalls, 1);
    repository.saveGate!.complete();
    expect(await first, SaveMessageResult.saved);
    expect(container.read(savedMessageActionsProvider), isEmpty);
  });

  test(
    'an in-flight action survives a screen closing and blocks another tap',
    () async {
      final repository = FakeSavedMessagesRepository()
        ..saveGate = Completer<void>();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      addTearDown(container.dispose);
      addTearDown(repository.changes.close);
      final subscription = container.listen(
        savedMessageActionsProvider,
        (_, _) {},
      );
      final first = container
          .read(savedMessageActionsProvider.notifier)
          .save('chat', 'message');
      subscription.close();
      await pumpEventQueue();
      final next = container.listen(savedMessageActionsProvider, (_, _) {});
      expect(
        await container
            .read(savedMessageActionsProvider.notifier)
            .save('chat', 'message'),
        isNull,
      );
      expect(repository.saveCalls, 1);
      repository.saveGate!.complete();
      expect(await first, SaveMessageResult.saved);
      next.close();
    },
  );

  test('a second unsave while the first is running is ignored', () async {
    final repository = FakeSavedMessagesRepository()
      ..unsaveGate = Completer<void>();
    final container = ProviderContainer(
      overrides: [
        savedMessagesRepositoryProvider.overrideWithValue(repository),
      ],
    );
    addTearDown(container.dispose);
    addTearDown(repository.changes.close);
    container.listen(savedMessageActionsProvider, (_, _) {});
    final actions = container.read(savedMessageActionsProvider.notifier);
    final first = actions.unsave('message');
    expect(await actions.unsave('message'), isFalse);
    expect(repository.unsaveCalls, 1);
    repository.unsaveGate!.complete();
    expect(await first, isTrue);
  });

  test('filter and query wait 250 ms and return matching items', () {
    fakeAsync((clock) {
      final repository = FakeSavedMessagesRepository()
        ..items.addAll([
          _item('1', 'a', 'Apple'),
          _item('2', 'b', 'apple'),
          _item('3', 'a', 'pear'),
        ]);
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      const filter = (conversationId: 'a', query: 'APPLE');
      final subscription = container.listen(
        savedMessagesProvider(filter),
        (_, _) {},
      );
      clock.elapse(const Duration(milliseconds: 249));
      expect(container.read(savedMessagesProvider(filter)).isLoading, isTrue);
      clock.elapse(const Duration(milliseconds: 1));
      clock.flushMicrotasks();
      expect(
        container
            .read(savedMessagesProvider(filter))
            .value!
            .items
            .single
            .messageId,
        '1',
      );
      subscription.close();
      container.dispose();
      repository.changes.close();
    });
  });

  test('steady changes during a slow read never keep the list away', () {
    fakeAsync((clock) {
      final repository = _Reads();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      const filter = (conversationId: null, query: null);
      final subscription = container.listen(
        savedMessagesProvider(filter),
        (_, _) {},
      );
      String? shown() => container
          .read(savedMessagesProvider(filter))
          .value
          ?.items
          .single
          .messageId;
      clock.flushMicrotasks();
      for (var i = 0; i < 20; i++) {
        repository.changes.add(null);
        clock.elapse(const Duration(milliseconds: 50));
      }
      // One read at a time, however many notices come.
      expect(repository.reads, hasLength(1));

      repository.reads[0].complete(_result('first'));
      clock.flushMicrotasks();
      expect(shown(), 'first');
      // The notices during it are answered by one more read.
      expect(repository.reads, hasLength(2));
      repository.reads[1].complete(_result('last'));
      clock.elapse(const Duration(seconds: 1));
      expect(shown(), 'last');
      expect(repository.reads, hasLength(2));

      subscription.close();
      container.dispose();
      repository.changes.close();
    });
  });

  test('a change after a failed read brings the list back', () {
    fakeAsync((clock) {
      final repository = _Reads();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      const filter = (conversationId: null, query: null);
      final subscription = container.listen(
        savedMessagesProvider(filter),
        (_, _) {},
      );
      clock.flushMicrotasks();
      repository.changes.add(null);
      repository.reads[0].completeError(StateError('failed'));
      clock.flushMicrotasks();
      expect(container.read(savedMessagesProvider(filter)).hasError, isTrue);
      clock.elapse(const Duration(milliseconds: 200));
      expect(repository.reads, hasLength(2));
      repository.reads[1].complete(_result('back'));
      clock.flushMicrotasks();
      final list = container.read(savedMessagesProvider(filter));
      expect(list.hasError, isFalse);
      expect(list.value!.items.single.messageId, 'back');

      subscription.close();
      container.dispose();
      repository.changes.close();
    });
  });

  test('change notices are coalesced for 200 ms', () {
    fakeAsync((clock) {
      final repository = _Reads();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      const filter = (conversationId: null, query: null);
      final subscription = container.listen(
        savedMessagesProvider(filter),
        (_, _) {},
      );
      clock.flushMicrotasks();
      expect(repository.reads, hasLength(1));
      repository.reads[0].complete(_result('first'));
      repository.changes.add(null);
      repository.changes.add(null);
      clock.elapse(const Duration(milliseconds: 199));
      expect(repository.reads, hasLength(1));
      clock.elapse(const Duration(milliseconds: 1));
      expect(repository.reads, hasLength(2));
      subscription.close();
      container.dispose();
      repository.changes.close();
    });
  });

  test('an older query cannot replace the new query', () {
    fakeAsync((clock) {
      final repository = _Reads();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      const old = (conversationId: null, query: 'old');
      const next = (conversationId: null, query: 'new');
      final first = container.listen(savedMessagesProvider(old), (_, _) {});
      clock.elapse(const Duration(milliseconds: 250));
      final second = container.listen(savedMessagesProvider(next), (_, _) {});
      clock.elapse(const Duration(milliseconds: 250));
      repository.reads[1].complete(_result('new'));
      clock.flushMicrotasks();
      repository.reads[0].complete(_result('old'));
      clock.flushMicrotasks();
      expect(
        container
            .read(savedMessagesProvider(next))
            .value!
            .items
            .single
            .messageId,
        'new',
      );
      first.close();
      second.close();
      container.dispose();
      repository.changes.close();
    });
  });

  test('failure is visible and invalidating retries', () async {
    final repository = _Reads();
    final container = ProviderContainer(
      overrides: [
        savedMessagesRepositoryProvider.overrideWithValue(repository),
      ],
    );
    addTearDown(container.dispose);
    addTearDown(repository.changes.close);
    const filter = (conversationId: null, query: null);
    container.listen(savedMessagesProvider(filter), (_, _) {});
    await pumpEventQueue();
    repository.reads.single.completeError(
      const RelayFailure(RelayErrorCode.network),
    );
    await pumpEventQueue();
    expect(container.read(savedMessagesProvider(filter)).hasError, isTrue);
    container.invalidate(savedMessagesReadProvider(filter));
    await pumpEventQueue();
    repository.reads.last.complete(_result('retry'));
    await pumpEventQueue();
    expect(
      container
          .read(savedMessagesProvider(filter))
          .value!
          .items
          .single
          .messageId,
      'retry',
    );
  });

  test(
    'full and unavailable results pass through and a failure can be retried',
    () async {
      final repository = FakeSavedMessagesRepository();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWithValue(repository),
        ],
      );
      addTearDown(container.dispose);
      addTearDown(repository.changes.close);
      container.listen(savedMessageActionsProvider, (_, _) {});
      final actions = container.read(savedMessageActionsProvider.notifier);
      repository.saveResult = SaveMessageResult.full;
      expect(await actions.save('chat', 'message'), SaveMessageResult.full);
      repository.saveResult = SaveMessageResult.notAvailable;
      expect(
        await actions.save('chat', 'message'),
        SaveMessageResult.notAvailable,
      );
      repository.saveGate = Completer<void>();
      final failed = actions.save('chat', 'message');
      repository.saveGate!.completeError(StateError('failed'));
      await expectLater(failed, throwsStateError);
      repository.saveGate = null;
      repository.saveResult = SaveMessageResult.saved;
      expect(await actions.save('chat', 'message'), SaveMessageResult.saved);
    },
  );

  test('account change clears actions and ignores a late completion', () async {
    final old = FakeChatRepository();
    final next = FakeChatRepository();
    final repository = FakeSavedMessagesRepository()
      ..saveGate = Completer<void>();
    final container = ProviderContainer(
      overrides: [
        chatRepositoryProvider.overrideWith(
          (ref) => ref.watch(_account) ? next : old,
        ),
        savedMessagesRepositoryProvider.overrideWithValue(repository),
      ],
    );
    addTearDown(container.dispose);
    addTearDown(repository.changes.close);
    container.listen(savedMessageActionsProvider, (_, _) {});
    final actions = container.read(savedMessageActionsProvider.notifier);
    final pending = actions.save('chat', 'message');
    container.read(_account.notifier).change();
    expect(container.read(savedMessageActionsProvider), isEmpty);
    final oldGate = repository.saveGate!;
    repository.saveGate = Completer<void>();
    final newer = container
        .read(savedMessageActionsProvider.notifier)
        .save('chat', 'message');
    oldGate.complete();
    expect(await pending, isNull);
    expect(container.read(savedMessageActionsProvider), contains('message'));
    repository.saveGate!.complete();
    await newer;
    expect(container.read(savedMessageActionsProvider), isEmpty);
  });

  test('account change discards a late saved list', () async {
    final oldChat = FakeChatRepository();
    final nextChat = FakeChatRepository();
    final old = _Reads();
    final next = _Reads();
    final container = ProviderContainer(
      overrides: [
        chatRepositoryProvider.overrideWith(
          (ref) => ref.watch(_account) ? nextChat : oldChat,
        ),
        savedMessagesRepositoryProvider.overrideWith(
          (ref) => ref.watch(_account) ? next : old,
        ),
      ],
    );
    addTearDown(container.dispose);
    addTearDown(old.changes.close);
    addTearDown(next.changes.close);
    const filter = (conversationId: null, query: null);
    container.listen(savedMessagesProvider(filter), (_, _) {});
    await pumpEventQueue();
    container.read(_account.notifier).change();
    await pumpEventQueue();
    expect(container.read(savedMessagesProvider(filter)).isLoading, isTrue);
    next.reads.single.complete(_result('new'));
    await pumpEventQueue();
    old.reads.single.complete(_result('old'));
    await pumpEventQueue();
    expect(
      container
          .read(savedMessagesProvider(filter))
          .value!
          .items
          .single
          .messageId,
      'new',
    );
  });

  test(
    'account change hides the previous account list while loading',
    () async {
      final old = _Reads();
      final next = _Reads();
      final container = ProviderContainer(
        overrides: [
          savedMessagesRepositoryProvider.overrideWith(
            (ref) => ref.watch(_account) ? next : old,
          ),
        ],
      );
      addTearDown(container.dispose);
      addTearDown(old.changes.close);
      addTearDown(next.changes.close);
      const filter = (conversationId: null, query: null);
      container.listen(savedMessagesProvider(filter), (_, _) {});
      await pumpEventQueue();
      old.reads.single.complete(_result('old'));
      await pumpEventQueue();
      expect(
        container
            .read(savedMessagesProvider(filter))
            .value!
            .items
            .single
            .messageId,
        'old',
      );
      container.read(_account.notifier).change();
      await pumpEventQueue();
      final loading = container.read(savedMessagesProvider(filter));
      expect(loading.isLoading, isTrue);
      expect(loading.value, isNull);
      next.reads.single.complete(_result('new'));
      await pumpEventQueue();
      expect(
        container
            .read(savedMessagesProvider(filter))
            .value!
            .items
            .single
            .messageId,
        'new',
      );
    },
  );

  test('saved flag survives message mapping and copying', () {
    final message = ChatMessage(
      id: 'm',
      clientMessageId: 'c',
      conversationId: 'chat',
      senderIsMe: true,
      sentAt: DateTime.utc(2026),
      saved: true,
    );
    expect(
      MessageItem.fromData(message.copyWith(status: ChatMessageStatus.sent))
          .saved,
      isTrue,
    );
    expect(
      MessageItem.fromData(
        ChatMessage(
          id: 'm',
          clientMessageId: 'c',
          conversationId: 'chat',
          senderIsMe: true,
          sentAt: DateTime.utc(2026),
        ),
      ).saved,
      isFalse,
    );
  });

  test('the chat message provider exposes the saved flag', () async {
    final repository = FakeChatRepository();
    repository.messages['chat'] = [
      ChatMessage(
        id: 'm',
        clientMessageId: 'c',
        conversationId: 'chat',
        senderIsMe: true,
        sentAt: DateTime.utc(2026),
        saved: true,
      ),
    ];
    final container = ProviderContainer(
      overrides: [chatRepositoryProvider.overrideWithValue(repository)],
    );
    addTearDown(container.dispose);
    container.listen(messageWindowProvider('chat'), (_, _) {});
    await pumpEventQueue();
    expect(
      container.read(messageWindowProvider('chat')).value!.items.single.saved,
      isTrue,
    );
  });
}
