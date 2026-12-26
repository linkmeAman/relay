import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/contact_action_controller.dart';
import 'package:relay/features/chat/application/conversation_controller.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/contact_fakes.dart';

void main() {
  late FakeChatRepository chats;
  late FakeContactsRepository contacts;
  late ProviderContainer providers;
  late ProviderSubscription<bool> screen;
  final action = contactActionProvider('c-1');

  void open() {
    chats = FakeChatRepository()
      ..conversations = [conversation(contact: mayBlock)];
    contacts = FakeContactsRepository();
    providers = ProviderContainer(
      overrides: [
        chatRepositoryProvider.overrideWithValue(chats),
        contactsRepositoryProvider.overrideWithValue(contacts),
      ],
    );
    addTearDown(providers.dispose);
    screen = providers.listen(action, (_, _) {});
  }

  setUp(() async {
    open();
    await pumpEventQueue();
  });

  Future<ContactChangeFailure?> block() => providers
      .read(action.notifier)
      .setBlocked(userId: 'u-alice', blocked: true);

  const almost = Duration(milliseconds: 9999);
  const lastBit = Duration(milliseconds: 1);

  /// Runs [body] in fake time; afterwards no timer and no provider is left.
  void inTime(void Function(FakeAsync time) body) => fakeAsync((time) {
    // A new one, so that its streams run in this time too.
    open();
    time.elapse(Duration.zero);
    body(time);
    screen.close();
    time.elapse(const Duration(minutes: 1));
    expect(time.pendingTimers, isEmpty);
    expect(providers.read(action.exists), isFalse, reason: 'nothing keeps it');
  });

  /// Starts a block; the list gets its result when it has one.
  List<ContactChangeFailure?> start(FakeAsync time) {
    final results = <ContactChangeFailure?>[];
    unawaited(block().then(results.add));
    time.elapse(Duration.zero);
    return results;
  }

  group('who can be blocked', () {
    // As a chat on screen does.
    setUp(() async {
      providers.listen(chatContactProvider('c-1'), (_, _) {});
      await pumpEventQueue();
    });
    ChatContact? contact() => providers.read(chatContactProvider('c-1'));

    test('nobody while the server sends no contact state', () async {
      chats.setContact(null);
      await pumpEventQueue();
      expect(contact(), isNull);
    });

    test(
      'Block needs the permission of the server, Unblock does not',
      () async {
        expect(contact()!.canChange, isTrue);
        for (final (blockedByMe, canBlock, canChange) in [
          (false, false, false),
          (true, false, true),
          (true, true, true),
        ]) {
          chats.setContact(
            ContactState(
              blockedByMe: blockedByMe,
              endedByMe: false,
              canBlock: canBlock,
            ),
          );
          await pumpEventQueue();
          expect(contact()!.canChange, canChange);
        }
      },
    );
  });

  test('it runs until the summary shows the confirmed state', () async {
    final gate = contacts.changeGate = Completer<void>();
    final result = block();
    expect(screen.read(), isTrue);
    gate.complete();
    await pumpEventQueue();
    expect(screen.read(), isTrue, reason: 'the phone has no new summary yet');

    // Another change of the chat is no confirmation.
    chats.setConversations([conversation(contact: mayBlock, unread: 1)]);
    await pumpEventQueue();
    expect(screen.read(), isTrue);

    chats.setContact(blocked);
    await pumpEventQueue();
    expect(await result, isNull);
    expect(screen.read(), isFalse);
    expect(contacts.changes, ['block u-alice c-1']);
  });

  test(
    'a summary that came before the answer ends it with the answer',
    () async {
      final gate = contacts.changeGate = Completer<void>();
      final result = block();
      chats.setContact(blocked);
      await pumpEventQueue();
      expect(screen.read(), isTrue);
      gate.complete();
      expect(await result, isNull);
      expect(screen.read(), isFalse);
    },
  );

  test('a second press while it runs asks nothing', () async {
    contacts.changeGate = Completer<void>();
    unawaited(block());
    expect(await block(), isNull);
    expect(contacts.changes, hasLength(1));
  });

  test('a refusal ends it at once, and it can be tried again', () async {
    for (final code in [
      RelayErrorCode.notFound,
      RelayErrorCode.unauthorized,
      RelayErrorCode.notSignedIn,
      RelayErrorCode.rateLimited,
      RelayErrorCode.invalidInput,
      RelayErrorCode.invalidRequest,
    ]) {
      contacts.changeFailure = RelayFailure(code);
      final failure = await block();
      expect((failure! as ContactChangeRefused).failure.code, code);
      expect(screen.read(), isFalse);
    }
    contacts.changeFailure = null;
    final last = block();
    chats.setContact(blocked);
    expect(await last, isNull);
    expect(contacts.changes, hasLength(7));
  });

  group('the wait for the summary has an end', () {
    for (final failure in [
      const RelayFailure(RelayErrorCode.network),
      const RelayFailure(RelayErrorCode.internal),
      const RelayFailure(RelayErrorCode.storage),
      const RelayFailure(RelayErrorCode.unknown),
      StateError('anything else'),
    ]) {
      test('after $failure: 10 seconds, then nobody knows', () {
        inTime((time) {
          contacts.changeFailure = failure;
          final results = start(time);
          time.elapse(almost);
          expect(screen.read(), isTrue);
          expect(results, isEmpty);
          time.elapse(lastBit);
          expect(screen.read(), isFalse);
          expect(results, [isA<ContactChangeUnconfirmed>()]);

          // The controls work again.
          contacts.changeFailure = null;
          final again = start(time);
          chats.setContact(blocked);
          time.elapse(Duration.zero);
          expect(again, [null]);
          expect(contacts.changes, hasLength(2));
        });
      });
    }

    test('after a confirmation: 10 seconds, and no error', () {
      inTime((time) {
        final results = start(time);
        time.elapse(almost);
        expect(screen.read(), isTrue);
        time.elapse(lastBit);
        expect(screen.read(), isFalse);
        expect(results, [null]);
      });
    });

    test('the summary shows it in time after a lost answer: no error', () {
      inTime((time) {
        contacts.changeFailure = const RelayFailure(RelayErrorCode.network);
        final results = start(time);
        time.elapse(almost);
        chats.setContact(blocked);
        time.elapse(Duration.zero);
        expect(screen.read(), isFalse);
        expect(results, [null]);
      });
    });

    test('the seconds of an earlier change do not count for the next', () {
      inTime((time) {
        start(time);
        time.elapse(const Duration(seconds: 6));
        chats.setContact(blocked);
        time.elapse(Duration.zero);
        expect(screen.read(), isFalse);
        chats.setContact(mayBlock);
        time.elapse(Duration.zero);

        final results = start(time);
        time.elapse(almost);
        expect(screen.read(), isTrue);
        expect(results, isEmpty);
        time.elapse(lastBit);
        expect(results, [null]);
      });
    });

    test('who has left the chat hears of no error if it was blocked', () {
      inTime((time) {
        contacts.changeFailure = const RelayFailure(RelayErrorCode.network);
        final results = start(time);
        screen.close();
        time.elapse(const Duration(seconds: 5));
        chats.setContact(blocked);
        time.elapse(const Duration(seconds: 5));
        expect(results, [null]);
      });
    });

    test('an account change ends it without a word', () {
      inTime((time) {
        contacts.changeFailure = const RelayFailure(RelayErrorCode.network);
        final results = start(time);
        time.elapse(const Duration(seconds: 5));
        providers.invalidate(contactActionProvider);
        time.elapse(Duration.zero);
        expect(results, [null]);
        expect(screen.read(), isFalse);
      });
    });
  });

  test('a lost answer is no error once the summary shows the change', () async {
    final gate = contacts.changeGate = Completer<void>();
    contacts.changeFailure = const RelayFailure(RelayErrorCode.network);
    final result = block();
    chats.setContact(blocked);
    await pumpEventQueue();
    gate.complete();
    expect(await result, isNull);
    expect(screen.read(), isFalse);
  });

  test('who leaves and comes back finds the running request', () async {
    final gate = contacts.changeGate = Completer<void>();
    final result = block();
    screen.close();
    await pumpEventQueue();
    screen = providers.listen(action, (_, _) {});
    expect(screen.read(), isTrue);
    expect(await block(), isNull);
    expect(contacts.changes, hasLength(1));

    screen.close();
    chats.setContact(blocked);
    gate.complete();
    await result;
    await pumpEventQueue();
    expect(providers.read(action.exists), isFalse, reason: 'nothing keeps it');
  });

  test('an answer for an account that has gone changes nothing', () async {
    final gate = contacts.changeGate = Completer<void>();
    contacts.changeFailure = const RelayFailure(RelayErrorCode.unauthorized);
    final result = block();
    providers.invalidate(contactActionProvider);
    await pumpEventQueue();
    expect(screen.read(), isFalse);
    gate.complete();
    expect(await result, isNull);
    expect(screen.read(), isFalse);
  });
}
