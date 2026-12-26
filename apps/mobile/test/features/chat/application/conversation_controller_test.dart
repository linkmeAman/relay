import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/application/conversation_controller.dart';
import 'package:relay/features/chat/application/timeline_builder.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/chat_info_fakes.dart';

/// Past the 300 ms markRead debounce.
Future<void> afterDebounce() =>
    Future<void>.delayed(const Duration(milliseconds: 350));

final _day = DateTime(2026, 12, 9, 10);

ChatMessage peer(int sequence) => message(
  id: 'p$sequence',
  mine: false,
  sequence: sequence,
  at: _day.add(Duration(minutes: sequence)),
);

final _accountProvider = NotifierProvider<_Account, String>(_Account.new);

class _Account extends Notifier<String> {
  @override
  String build() => 'A';

  void select(String account) => state = account;
}

/// A container whose conversation controller and timeline stay alive.
ProviderContainer _listen(FakeChatRepository repository) {
  final providers = ProviderContainer(
    overrides: [chatRepositoryProvider.overrideWithValue(repository)],
  );
  addTearDown(providers.dispose);
  final controller = providers.listen(
    conversationControllerProvider('c-1'),
    (_, _) {},
  );
  final timeline = providers.listen(timelineProvider('c-1'), (_, _) {});
  addTearDown(controller.close);
  addTearDown(timeline.close);
  return providers;
}

ConversationController controllerOf(ProviderContainer providers) =>
    providers.read(conversationControllerProvider('c-1').notifier);

Future<ProviderContainer> open(FakeChatRepository repository) async {
  final providers = _listen(repository);
  await pumpEventQueue();
  controllerOf(providers).setVisibleConfirmed(100000);
  return providers;
}

/// [open] on the clock of a test, which only moves when the test says so.
ProviderContainer openIn(FakeAsync async, FakeChatRepository repository) {
  final providers = _listen(repository);
  async.settle();
  controllerOf(providers).setVisibleConfirmed(100000);
  return providers;
}

extension on FakeAsync {
  /// Runs what is due now and moves no time.
  void settle() => elapse(Duration.zero);

  /// Past the markRead debounce.
  void debounce() => elapse(ConversationController.markReadDebounce * 1.2);
}

void main() {
  late FakeChatRepository repository;

  setUp(() {
    repository = FakeChatRepository()
      ..conversations = [conversation(lastRead: 2, unread: 2)]
      ..messages = {
        'c-1': [peer(4), peer(3), peer(2), peer(1)],
      };
  });

  test(
    'a new summary of the same peer does not notify peer listeners',
    () async {
      final providers = ProviderContainer(
        overrides: [chatRepositoryProvider.overrideWithValue(repository)],
      );
      addTearDown(providers.dispose);
      var notifications = 0;
      final peer = providers.listen(chatPeerProvider('c-1'), (_, _) {
        notifications += 1;
      });
      addTearDown(peer.close);
      await pumpEventQueue();
      final before = notifications;
      repository.setConversations([conversation(lastRead: 3, unread: 1)]);
      await pumpEventQueue();
      expect(peer.read().value?.handle, 'alice');
      expect(notifications, before);
      repository.setConversations([conversation(peerDeleted: true)]);
      await pumpEventQueue();
      expect(peer.read().value?.deleted, isTrue);
      expect(notifications, greaterThan(before));
    },
  );

  test('stale_ui_after_event refreshes list and open conversation', () async {
    final providers = ProviderContainer(
      overrides: [chatRepositoryProvider.overrideWithValue(repository)],
    );
    addTearDown(providers.dispose);
    final list = providers.listen(conversationsProvider, (_, _) {});
    final openPeer = providers.listen(chatPeerProvider('c-1'), (_, _) {});
    addTearDown(list.close);
    addTearDown(openPeer.close);
    await pumpEventQueue();
    expect(list.read().value!.single.peerDeleted, isFalse);
    expect(openPeer.read().value!.deleted, isFalse);

    repository.setConversations([
      conversation(peerHandle: 'hidden', peerDeleted: true),
    ]);
    await pumpEventQueue();
    expect(list.read().value!.single.peerDeleted, isTrue);
    expect(openPeer.read().value!.deleted, isTrue);
  });

  test(
    'loading alone does not mark read before visibility is reported',
    () async {
      final providers = ProviderContainer(
        overrides: [chatRepositoryProvider.overrideWithValue(repository)],
      );
      addTearDown(providers.dispose);
      final subscription = providers.listen(
        conversationControllerProvider('c-1'),
        (_, _) {},
      );
      addTearDown(subscription.close);
      await pumpEventQueue();
      await afterDebounce();
      expect(repository.markedRead, isEmpty);
    },
  );

  test('a reset-seeded local cursor is still reported when visible', () async {
    repository.conversations = [conversation(lastRead: 4)];
    final providers = await open(repository);
    await afterDebounce();
    expect(repository.markedRead.single.upTo, 4);
    expect(
      providers.read(conversationControllerProvider('c-1')).lastReadAtOpen,
      4,
    );
  });

  test('late failure cannot undo a newer successful read', () async {
    final first = repository.markReadGates[4] = Completer<void>();
    final second = repository.markReadGates[5] = Completer<void>();
    final providers = await open(repository);
    await afterDebounce();
    repository.setMessages('c-1', [peer(5), ...repository.messages['c-1']!]);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [4, 5]);
    second.complete();
    await pumpEventQueue();
    first.completeError(StateError('write failed'));
    await pumpEventQueue();
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );
    controller.setAtBottom(false);
    controller.setAtBottom(true);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [4, 5]);

    // Two overlapping reads fail, the newer one last: 5 stays the newest
    // successful read, so 6 counts as unread again and is not taken as done.
    final third = repository.markReadGates[6] = Completer<void>();
    final fourth = repository.markReadGates[7] = Completer<void>();
    repository.setMessages('c-1', [peer(6), ...repository.messages['c-1']!]);
    await afterDebounce();
    repository.setMessages('c-1', [peer(7), ...repository.messages['c-1']!]);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [4, 5, 6, 7]);
    third.completeError(StateError('write failed'));
    await pumpEventQueue();
    fourth.completeError(StateError('write failed'));
    await pumpEventQueue();
    repository.markReadGates.clear();
    controller.setVisibleConfirmed(6);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [4, 5, 6, 7, 6]);
  });

  test('a newer read that fails after an older one is tried again', () async {
    final first = repository.markReadGates[4] = Completer<void>();
    final second = repository.markReadGates[5] = Completer<void>();
    final providers = await open(repository);
    await afterDebounce();
    repository.setMessages('c-1', [peer(5), ...repository.messages['c-1']!]);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [4, 5]);
    first.complete();
    await pumpEventQueue();
    second.completeError(StateError('write failed'));
    await pumpEventQueue();
    repository.markReadGates.clear();
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );
    // The second trigger finds 5 done and marks nothing more.
    for (var trigger = 0; trigger < 2; trigger += 1) {
      controller.setAtBottom(false);
      controller.setAtBottom(true);
      await afterDebounce();
      expect(repository.markedRead.map((call) => call.upTo), [4, 5, 5]);
    }
  });

  test('a failed write can be retried on the next trigger', () async {
    final gate = repository.markReadGates[4] = Completer<void>();
    final providers = await open(repository);
    await afterDebounce();
    gate.completeError(StateError('write failed'));
    await pumpEventQueue();
    repository.markReadGates.remove(4);
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );
    controller.setAtBottom(false);
    controller.setAtBottom(true);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [4, 4]);
  });

  test('markRead marks the newest confirmed sequence, debounced', () async {
    final providers = await open(repository);
    expect(repository.markedRead, isEmpty);

    await afterDebounce();
    expect(repository.markedRead, [(conversationId: 'c-1', upTo: 4)]);
    expect(
      providers.read(conversationControllerProvider('c-1')).lastReadAtOpen,
      2,
    );
  });

  test('pending messages never count: markRead uses a confirmed one', () async {
    repository.messages['c-1'] = [
      message(id: 'mine', status: ChatMessageStatus.pending),
      peer(3),
      peer(2),
    ];
    await open(repository);
    await afterDebounce();

    expect(repository.markedRead.single.upTo, 3);
  });

  test('the divider uses the read cursor captured on open', () async {
    final providers = await open(repository);
    await afterDebounce();
    // The engine moved the cursor; a reloaded summary would say 4.
    repository.conversations = [conversation(lastRead: 4)];
    repository.setMessages('c-1', [peer(5), ...repository.messages['c-1']!]);
    await pumpEventQueue();

    final entries = providers.read(timelineProvider('c-1')).value!.entries;
    final divider = entries.indexOf(const TimelineUnreadDivider());
    expect(divider, greaterThan(0));
    // Directly above p3, the first peer message after 2.
    final below = entries[divider - 1] as TimelineBubble;
    expect(below.item.id, 'p3');
  });

  test('the divider stays when the stored summary changes', () async {
    final providers = await open(repository);
    repository.setConversations([conversation(lastRead: 4)]);
    await pumpEventQueue();

    expect(
      providers
          .read(conversationSummaryProvider('c-1'))
          .value
          ?.lastReadSequence,
      4,
    );
    expect(
      providers.read(conversationControllerProvider('c-1')).lastReadAtOpen,
      2,
    );
    final entries = providers.read(timelineProvider('c-1')).value!.entries;
    expect(entries, contains(const TimelineUnreadDivider()));
  });

  test('the same summary again tells nobody', () async {
    final start = DateTime.utc(2026, 5, 3, 8);
    repository.conversations = [conversation(startedAt: start)];
    final providers = ProviderContainer(
      overrides: [chatRepositoryProvider.overrideWithValue(repository)],
    );
    addTearDown(providers.dispose);
    final starts = <DateTime?>[];
    final summaries = <AsyncValue<ConversationItem?>>[];
    providers
      ..listen(chatStartProvider('c-1'), (_, next) => starts.add(next))
      ..listen(
        conversationSummaryProvider('c-1'),
        (_, next) => summaries.add(next),
      );
    await pumpEventQueue();
    expect(starts, [start]);
    expect(summaries, hasLength(1));

    repository.setConversations([conversation(startedAt: start)]);
    await pumpEventQueue();
    expect(starts, [start]);
    expect(summaries, hasLength(1));

    // Only the start is new.
    final corrected = start.subtract(const Duration(days: 1));
    repository.setConversations([conversation(startedAt: corrected)]);
    await pumpEventQueue();
    expect(starts, [start, corrected]);
    expect(summaries, hasLength(2));
  });

  test('a chat that follows a failed first read replaces the error', () {
    // Riverpod itself tries again after any failure but a storage failure.
    for (final (code, tries) in [
      (RelayErrorCode.storage, 1),
      (RelayErrorCode.unknown, 2),
    ]) {
      fakeAsync((async) {
        final repository = ScriptedSummaryRepository();
        final providers = ProviderContainer(
          overrides: [chatRepositoryProvider.overrideWithValue(repository)],
        );
        addTearDown(providers.dispose);
        providers
          ..listen(chatPeerProvider('c-1'), (_, _) {})
          ..listen(conversationControllerProvider('c-1'), (_, _) {});
        AsyncValue<ChatPeer?> peer() => providers.read(chatPeerProvider('c-1'));

        repository.watches.single.addError(RelayFailure(code));
        async.flushMicrotasks();
        expect(peer().hasError, code == RelayErrorCode.storage);

        final chat = conversation(lastRead: 4);
        repository.watches.single.add(chat);
        async.flushMicrotasks();
        expect(peer().value?.handle, 'alice');

        async.elapse(const Duration(seconds: 1));
        expect(repository.watches, hasLength(tries));
        repository.watches.last.add(chat);
        async.elapse(const Duration(minutes: 1));
        expect(peer().value?.handle, 'alice');
        expect(repository.watches, hasLength(tries));
        // Decided by the failed read: no divider appears later.
        expect(
          providers.read(conversationControllerProvider('c-1')).lastReadAtOpen,
          0,
        );
      });
    }
  });

  test(
    'CI-101 neither name nor start of the old account outlives it',
    () async {
      final old = FakeChatRepository()
        ..conversations = [conversation(startedAt: DateTime.utc(2026, 5, 3))];
      final next = SummaryChatRepository()
        ..conversations = [conversation(peerHandle: 'bob')]
        ..summaryGate = Completer<void>();
      final providers = ProviderContainer(
        overrides: [
          chatRepositoryProvider.overrideWith(
            (ref) => ref.watch(_accountProvider) == 'A' ? old : next,
          ),
        ],
      );
      addTearDown(providers.dispose);
      providers
        ..listen(chatPeerProvider('c-1'), (_, _) {})
        ..listen(chatStartProvider('c-1'), (_, _) {});
      await pumpEventQueue();
      expect(providers.read(chatPeerProvider('c-1')).value?.handle, 'alice');
      expect(providers.read(chatStartProvider('c-1')), isNotNull);

      providers.read(_accountProvider.notifier).select('B');
      expect(providers.read(chatPeerProvider('c-1')).value, isNull);
      expect(providers.read(chatStartProvider('c-1')), isNull);
      old.setConversations([conversation(startedAt: DateTime.utc(2026, 5, 4))]);
      await pumpEventQueue();
      expect(providers.read(chatPeerProvider('c-1')).value, isNull);
      expect(providers.read(chatStartProvider('c-1')), isNull);

      next.summaryGate!.complete();
      await pumpEventQueue();
      expect(providers.read(chatPeerProvider('c-1')).value?.handle, 'bob');
      expect(providers.read(chatStartProvider('c-1')), isNull);
    },
  );

  test('nothing is marked while scrolled up', () async {
    final providers = await open(repository);
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );
    controller.setAtBottom(false);
    await afterDebounce();
    expect(repository.markedRead, isEmpty);

    controller.setAtBottom(true);
    await afterDebounce();
    expect(repository.markedRead.single.upTo, 4);
  });

  test('nothing is marked while the app is not resumed', () async {
    final providers = await open(repository);
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );
    controller.setResumed(false);
    await afterDebounce();
    expect(repository.markedRead, isEmpty);

    controller.setResumed(true);
    await afterDebounce();
    expect(repository.markedRead.single.upTo, 4);
  });

  test('new peer messages at the bottom are marked again', () {
    fakeAsync((async) {
      openIn(async, repository);
      async.debounce();

      repository.setMessages('c-1', [peer(5), ...repository.messages['c-1']!]);
      async.debounce();

      expect(repository.markedRead.map((call) => call.upTo), [4, 5]);
    });
  });

  test(
    'peer messages that arrive while scrolled up count for the badge',
    () async {
      final providers = await open(repository);
      final controller = providers.read(
        conversationControllerProvider('c-1').notifier,
      );
      controller.setAtBottom(false);

      repository.setMessages('c-1', [
        peer(6),
        peer(5),
        message(id: 'mine', sequence: 7),
        ...repository.messages['c-1']!,
      ]);
      await pumpEventQueue();
      expect(
        providers.read(conversationControllerProvider('c-1')).newWhileAway,
        2,
      );

      controller.setAtBottom(true);
      expect(
        providers.read(conversationControllerProvider('c-1')).newWhileAway,
        0,
      );
    },
  );

  test('loadOlder runs once per in-flight request', () async {
    repository.loadOlderGate = Completer<void>();
    final providers = await open(repository);
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );

    final first = controller.loadOlder();
    unawaited(controller.loadOlder());
    expect(
      providers.read(conversationControllerProvider('c-1')).loadingOlder,
      isTrue,
    );
    expect(repository.loadOlderCalls, 1);

    repository.loadOlderGate!.complete();
    await first;
    expect(
      providers.read(conversationControllerProvider('c-1')).loadingOlder,
      isFalse,
    );
    await controller.loadOlder();
    expect(repository.loadOlderCalls, 2);
  });

  test('markRead caps at the highest visible confirmed sequence', () async {
    final providers = await open(repository);
    final controller = providers.read(
      conversationControllerProvider('c-1').notifier,
    );

    controller.setVisibleConfirmed(0);
    await afterDebounce();
    expect(repository.markedRead, isEmpty);

    controller.setVisibleConfirmed(3);
    await afterDebounce();
    expect(repository.markedRead, [(conversationId: 'c-1', upTo: 3)]);

    controller.setVisibleConfirmed(4);
    await afterDebounce();
    expect(repository.markedRead.map((call) => call.upTo), [3, 4]);
  });

  group('the gate', () {
    List<int> marks() => [for (final call in repository.markedRead) call.upTo];

    /// What [openIn] does, with [viewer] in front and [visible] in view.
    ConversationController openWith(
      FakeAsync async,
      Object viewer,
      int visible,
    ) {
      return controllerOf(openIn(async, repository))
        ..setVisibleConfirmed(0)
        ..openGate(viewer, atBottom: true, visibleConfirmed: visible);
    }

    /// A read mark that fails every time it is asked for.
    void failMarksOf(int sequence) =>
        repository.markReadGates[sequence] = Completer<void>()
          ..future.ignore()
          ..completeError(StateError('write failed'));

    test('closed, it starts nothing and trusts no report', () {
      fakeAsync((async) {
        final screen = Object();
        final controller = openWith(async, screen, 4)..closeGate(screen);
        async.debounce();
        expect(marks(), isEmpty);

        repository.setMessages('c-1', [
          peer(5),
          ...repository.messages['c-1']!,
        ]);
        async.debounce();
        controller
          ..setVisibleConfirmed(4)
          ..setVisibleConfirmed(5);
        async.debounce();
        controller
          ..setResumed(false)
          ..setResumed(true)
          ..setAtBottom(false)
          ..setAtBottom(true);
        async.debounce();
        expect(marks(), isEmpty);

        // Neither the numbers from before nor the ones reported meanwhile are
        // trusted: only what is measured now counts.
        controller.openGate(screen, atBottom: true, visibleConfirmed: 0);
        async.debounce();
        expect(marks(), isEmpty);
        controller.setVisibleConfirmed(5);
        async.debounce();
        expect(marks(), [5]);
      });
    });

    test('a mark the engine already has may finish', () {
      fakeAsync((async) {
        final gate = repository.markReadGates[4] = Completer<void>();
        final screen = Object();
        final controller = openWith(async, screen, 4);
        async.debounce();
        expect(marks(), [4]);
        controller.closeGate(screen);
        gate.complete();
        async.settle();
        controller.openGate(screen, atBottom: true, visibleConfirmed: 4);
        async.debounce();
        expect(marks(), [4]);
      });
    });

    test('a mark that failed meanwhile is tried again once', () {
      fakeAsync((async) {
        final gate = repository.markReadGates[4] = Completer<void>();
        final screen = Object();
        final controller = openWith(async, screen, 4);
        async.debounce();
        controller.closeGate(screen);
        gate.completeError(StateError('write failed'));
        async.settle();
        repository.markReadGates.clear();
        async.elapse(const Duration(minutes: 1));
        expect(marks(), [4]);

        controller.openGate(screen, atBottom: true, visibleConfirmed: 4);
        async.elapse(const Duration(minutes: 1));
        expect(marks(), [4, 4]);
      });
    });

    test('a mark that fails after uncovering is sent again', () {
      fakeAsync((async) {
        final gate = repository.markReadGates[4] = Completer<void>();
        final screen = Object();
        final controller = openWith(async, screen, 4);
        async.debounce();
        controller
          ..closeGate(screen)
          ..openGate(screen, atBottom: true, visibleConfirmed: 4);
        async.debounce();
        // The first one still runs, so there is nothing to add yet.
        expect(marks(), [4]);

        repository.markReadGates.clear();
        gate.completeError(StateError('write failed'));
        async.settle();
        expect(marks(), [4], reason: 'it waits for the debounce');
        async.elapse(const Duration(minutes: 1));
        expect(marks(), [4, 4]);
      });
    });

    test('a lasting failure ends, and the next event starts afresh', () {
      fakeAsync((async) {
        failMarksOf(4);
        final controller = openWith(async, Object(), 4);
        async.elapse(const Duration(hours: 1));
        const attempts = 1 + ConversationController.markReadRetries;
        expect(marks(), List.filled(attempts, 4));
        expect(async.pendingTimers, isEmpty);

        repository.markedRead.clear();
        controller
          ..setResumed(false)
          ..setResumed(true);
        async.elapse(const Duration(hours: 1));
        expect(marks(), List.filled(attempts, 4));

        repository.markedRead.clear();
        repository.markReadGates.clear();
        repository.setMessages('c-1', [
          peer(5),
          ...repository.messages['c-1']!,
        ]);
        async.elapse(const Duration(hours: 1));
        expect(marks(), [4]);
      });
    });

    test('a failure is not tried again while nothing may be marked', () {
      for (final stop in <void Function(ConversationController, Object)>[
        (controller, screen) => controller.closeGate(screen),
        (controller, _) => controller.setResumed(false),
        (controller, _) => controller.setAtBottom(false),
      ]) {
        fakeAsync((async) {
          repository.markedRead.clear();
          final gate = repository.markReadGates[4] = Completer<void>();
          final screen = Object();
          final controller = openWith(async, screen, 4);
          async.debounce();
          stop(controller, screen);
          gate.completeError(StateError('write failed'));
          async.settle();
          expect(async.pendingTimers, isEmpty);
          async.elapse(const Duration(minutes: 1));
          expect(marks(), [4]);
        });
      }
    });

    test('only the screen that has it can close it', () {
      fakeAsync((async) {
        final lower = Object();
        final upper = Object();
        openWith(async, lower, 0)
          ..closeGate(lower)
          ..openGate(upper, atBottom: true, visibleConfirmed: 4)
          ..closeGate(lower);
        async.debounce();
        expect(marks(), [4]);
      });
    });

    test('a restart for another account closes it and forgets all', () {
      fakeAsync((async) {
        final late = repository.markReadGates[4] = Completer<void>();
        final screen = Object();
        final providers = openIn(async, repository);
        final provider = conversationControllerProvider('c-1');
        final controller = controllerOf(providers)
          ..openGate(screen, atBottom: true, visibleConfirmed: 4);
        async.debounce();
        expect(marks(), [4]);
        repository.setMessages('c-1', [
          peer(5),
          ...repository.messages['c-1']!,
        ]);
        async.settle();
        controller.setVisibleConfirmed(5);
        final generation = providers.read(provider).generation;

        providers.invalidate(provider);
        controller.setVisibleConfirmed(5);
        async.debounce();
        late.complete();
        async.debounce();
        expect(marks(), [4]);
        expect(providers.read(provider).generation, generation + 1);

        // The old account had read 4; the new one starts from nothing.
        controller.openGate(screen, atBottom: true, visibleConfirmed: 3);
        async.debounce();
        expect(marks(), [4, 3]);
      });
    });

    test('an account change ends the attempts of the old account', () {
      fakeAsync((async) {
        failMarksOf(4);
        final screen = Object();
        final providers = openIn(async, repository);
        final provider = conversationControllerProvider('c-1');
        controllerOf(providers)
            .openGate(screen, atBottom: true, visibleConfirmed: 4);
        async.debounce();
        expect(marks(), [4]);
        providers.invalidate(provider);
        async.elapse(const Duration(minutes: 1));
        expect(marks(), [4]);
        expect(providers.read(provider).generation, 1);
        async.elapse(const Duration(minutes: 1));
        expect(marks(), [4]);
      });
    });

    test('a late failure of the old account leaves the new one alone', () {
      fakeAsync((async) {
        final late = repository.markReadGates[4] = Completer<void>();
        failMarksOf(3);
        final screen = Object();
        final providers = openIn(async, repository);
        final provider = conversationControllerProvider('c-1');
        final controller = controllerOf(providers)
          ..openGate(screen, atBottom: true, visibleConfirmed: 4);
        async.debounce();
        providers.invalidate(provider);
        expect(providers.read(provider).generation, 1);
        async.settle();
        controller.openGate(screen, atBottom: true, visibleConfirmed: 3);
        async.debounce();
        expect(marks(), [4, 3]);

        late.completeError(StateError('write failed'));
        async.elapse(const Duration(hours: 1));
        const attempts = 1 + ConversationController.markReadRetries;
        expect(marks(), [4, ...List.filled(attempts, 3)]);
      });
    });
  });
}
