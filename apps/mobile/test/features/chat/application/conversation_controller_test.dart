import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/chat/application/conversation_controller.dart';
import 'package:relay/features/chat/application/timeline_builder.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';

import '../../../support/chat_fakes.dart';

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

/// A container whose conversation controller and timeline stay alive.
Future<ProviderContainer> open(FakeChatRepository repository) async {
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
  await pumpEventQueue();
  return providers;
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

  test('new peer messages at the bottom are marked again', () async {
    await open(repository);
    await afterDebounce();

    repository.setMessages('c-1', [peer(5), ...repository.messages['c-1']!]);
    await afterDebounce();

    expect(repository.markedRead.map((call) => call.upTo), [4, 5]);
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
}
