import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/blocked_people_controller.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';

import '../../../support/contact_fakes.dart';

const _alice = BlockedPerson(userId: 'u-alice', handle: 'alice');
const _bob = BlockedPerson(userId: 'u-bob', handle: 'bob');
const _network = RelayFailure(RelayErrorCode.network);

void main() {
  late FakeContactsRepository contacts;
  late ProviderContainer providers;
  late ProviderSubscription<BlockedPeopleState> screen;

  /// Opens the list over [pages], keyed by the cursor that asks for them.
  Future<void> open(Map<String?, BlockedPeoplePage> pages) async {
    contacts = FakeContactsRepository()..pages = pages;
    providers = ProviderContainer(
      overrides: [contactsRepositoryProvider.overrideWithValue(contacts)],
    );
    addTearDown(providers.dispose);
    screen = providers.listen(blockedPeopleControllerProvider, (_, _) {});
    expect(screen.read(), isA<BlockedPeopleLoading>());
    await pumpEventQueue();
  }

  BlockedPeopleController list() =>
      providers.read(blockedPeopleControllerProvider.notifier);
  BlockedPeopleData data() => screen.read() as BlockedPeopleData;
  List<String> names() => [for (final person in data().people) person.handle];

  const twoPages = {
    null: BlockedPeoplePage(people: [_alice], nextCursor: 'p2'),
    'p2': BlockedPeoplePage(people: [_alice, _bob]),
  };

  test('two pages, one request each, and nobody twice', () async {
    await open(twoPages);
    expect(names(), ['alice']);
    unawaited(list().loadMore());
    unawaited(list().loadMore());
    expect(data().loadingMore, isTrue);
    await pumpEventQueue();
    expect(names(), ['alice', 'bob']);
    expect(data().nextCursor, isNull);
    await list().loadMore();
    expect(contacts.reads, [null, 'p2']);
  });

  test('empty pages are skipped until somebody is there', () async {
    await open(const {
      null: BlockedPeoplePage(people: [], nextCursor: 'p2'),
      'p2': BlockedPeoplePage(people: [], nextCursor: 'p3'),
      'p3': BlockedPeoplePage(people: [_bob]),
    });
    expect(names(), ['bob']);
    expect(contacts.reads, [null, 'p2', 'p3']);
  });

  test('a cursor that repeats itself ends the list', () async {
    await open(const {
      null: BlockedPeoplePage(people: [], nextCursor: 'p2'),
      'p2': BlockedPeoplePage(people: [], nextCursor: 'p2'),
    });
    expect(contacts.reads, [null, 'p2']);
    expect(data().people, isEmpty);
    expect(data().nextCursor, isNull);
  });

  test(
    'an error on the second page keeps the first and can be retried',
    () async {
      await open(twoPages);
      contacts.readFailure = _network;
      await list().loadMore();
      expect(names(), ['alice']);
      expect(data().loadMoreFailure, _network);
      expect(data().loadingMore, isFalse);
      contacts.readFailure = null;
      await list().loadMore();
      expect(names(), ['alice', 'bob']);
      expect(data().loadMoreFailure, isNull);
    },
  );

  test('an unblocked row goes only after the answer', () async {
    await open(const {
      null: BlockedPeoplePage(people: [_alice, _bob]),
    });
    final gate = contacts.changeGate = Completer<void>();
    final result = list().unblock('u-alice');
    expect(await list().unblock('u-alice'), isNull);
    expect(names(), ['alice', 'bob']);
    expect(data().unblockingIds, {'u-alice'});
    gate.complete();
    expect(await result, isA<Unblocked>());
    expect(names(), ['bob']);
    expect(data().unblockingIds, isEmpty);
    expect(contacts.changes, ['unblock u-alice -']);
  });

  test('a failed unblock keeps the row and can be tried again', () async {
    await open(const {
      null: BlockedPeoplePage(people: [_alice]),
    });
    for (final (thrown, code) in [
      (_network, RelayErrorCode.network),
      (StateError('anything else'), RelayErrorCode.internal),
    ]) {
      contacts.changeFailure = thrown;
      final result = await list().unblock('u-alice');
      expect((result! as UnblockFailed).failure.code, code);
      expect(names(), ['alice']);
      expect(data().unblockingIds, isEmpty);
    }
  });

  test('with the last row gone the next page comes by itself', () async {
    await open(const {
      null: BlockedPeoplePage(people: [_alice], nextCursor: 'p2'),
      'p2': BlockedPeoplePage(people: [_bob]),
    });
    await list().unblock('u-alice');
    await pumpEventQueue();
    expect(names(), ['bob']);
  });

  test('leaving during a request is no error', () async {
    await open(twoPages);
    contacts.changeGate = Completer<void>();
    contacts.readGate = Completer<void>();
    final unblocking = list().unblock('u-alice');
    final loading = list().loadMore();
    screen.close();
    await pumpEventQueue();
    contacts.changeGate!.complete();
    contacts.readGate!.complete();
    await loading;
    expect(await unblocking, isNull);
  });

  for (final (name, failure) in [
    ('a known error', _network),
    ('any other error', StateError('anything else')),
  ]) {
    test('$name that comes after the list has gone says nothing', () async {
      const onePage = {
        null: BlockedPeoplePage(people: [_alice]),
      };
      await open(onePage);
      contacts.changeFailure = failure;
      var gate = contacts.changeGate = Completer<void>();
      final left = list().unblock('u-alice');
      screen.close();
      await pumpEventQueue();
      gate.complete();
      expect(await left, isNull);

      // The same when the list was read anew, for another account.
      await open(onePage);
      contacts.changeFailure = failure;
      gate = contacts.changeGate = Completer<void>();
      final old = list().unblock('u-alice');
      providers.invalidate(blockedPeopleControllerProvider);
      await pumpEventQueue();
      gate.complete();
      expect(await old, isNull);
      expect(names(), ['alice']);
      expect(data().unblockingIds, isEmpty);
    });
  }
}
