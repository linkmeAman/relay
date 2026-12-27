import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_card_slice.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/presentation/screens/blocked_people_screen.dart';

import '../../../support/contact_fakes.dart';
import '../../../support/pump.dart';

const _alice = BlockedPerson(userId: 'u-alice', handle: 'alice');
const _bob = BlockedPerson(userId: 'u-bob', handle: 'bob');
const _network = RelayFailure(RelayErrorCode.network);
const _networkText =
    'Cannot reach the server. Check the address and your connection.';

final _empty = find.text('No blocked people');

Future<void> _pump(
  WidgetTester tester,
  FakeContactsRepository contacts, {
  TextScaler textScaler = TextScaler.noScaling,
  bool settle = true,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      const BlockedPeopleScreen(),
      overrides: [contactsRepositoryProvider.overrideWithValue(contacts)],
      textScaler: textScaler,
    ),
  );
  settle ? await tester.pumpAndSettle() : await tester.pump();
}

FakeContactsRepository _with(Map<String?, BlockedPeoplePage> pages) =>
    FakeContactsRepository()..pages = pages;

FakeContactsRepository _twoPeople() => _with(const {
  null: BlockedPeoplePage(people: [_alice, _bob]),
});

FakeContactsRepository _twoPages() => _with(const {
  null: BlockedPeoplePage(people: [_alice], nextCursor: 'p2'),
  'p2': BlockedPeoplePage(people: [_bob]),
});

/// The Unblock button in the row of [handle].
Finder _unblock(String handle) => find.descendant(
  of: find.ancestor(
    of: find.text('@$handle'),
    matching: find.byType(MergeSemantics),
  ),
  matching: find.byType(FilledButton),
);

void main() {
  testWidgets('a hidden name stays readable and can be unblocked', (
    tester,
  ) async {
    final contacts = _with(const {
      null: BlockedPeoplePage(
        people: [BlockedPerson(userId: 'hidden', handle: '', nameHidden: true)],
      ),
    });
    await _pump(tester, contacts);
    expect(find.text('Somebody from Memes'), findsOneWidget);
    expect(find.byIcon(Icons.person_outline_rounded), findsOneWidget);
    await tester.tap(find.text('Unblock'));
    await tester.pumpAndSettle();
    expect(contacts.changes, ['unblock hidden -']);
    expect(find.text('Unblocked somebody from Memes.'), findsOneWidget);
  });

  testWidgets('a hidden name appears in an unblock error', (tester) async {
    final contacts = _with(const {
      null: BlockedPeoplePage(
        people: [BlockedPerson(userId: 'hidden', handle: '', nameHidden: true)],
      ),
    })..changeFailure = const RelayFailure(RelayErrorCode.notFound);
    await _pump(tester, contacts);
    await tester.tap(find.text('Unblock'));
    await tester.pumpAndSettle();
    expect(
      find.text("Couldn't unblock somebody from Memes. Try again."),
      findsOneWidget,
    );
    expect(find.text('Somebody from Memes'), findsOneWidget);
  });

  testWidgets('the rows make one card, like the chats', (tester) async {
    await _pump(tester, _twoPages());
    List<(int, int)> slices() => [
      for (final slice in tester.widgetList<RelayCardSlice>(
        find.byType(RelayCardSlice),
      ))
        (slice.index, slice.length),
    ];
    // "Load more" stands below the card, not in it.
    expect(slices(), [(0, 1)]);
    await tester.tap(find.text('Load more'));
    await tester.pumpAndSettle();
    expect(slices(), [(0, 2), (1, 2)]);
  });

  testWidgets('loading, then nobody', (tester) async {
    final contacts = FakeContactsRepository();
    final gate = contacts.readGate = Completer<void>();
    await _pump(tester, contacts, settle: false);
    expect(find.text('Loading blocked people'), findsOneWidget);
    expect(_empty, findsNothing);
    gate.complete();
    await tester.pumpAndSettle();
    expect(_empty, findsOneWidget);
  });

  testWidgets('an error offers Retry, which reads again', (tester) async {
    final contacts = _twoPeople()..readFailure = _network;
    await _pump(tester, contacts);
    expect(find.text(_networkText), findsOneWidget);
    expect(_empty, findsNothing);
    contacts.readFailure = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('@alice'), findsOneWidget);
    expect(find.text('@bob'), findsOneWidget);
  });

  testWidgets('the second page comes on request; its error keeps the first', (
    tester,
  ) async {
    final contacts = _twoPages();
    await _pump(tester, contacts);
    contacts.readFailure = _network;
    await tester.tap(find.text('Load more'));
    await tester.pumpAndSettle();
    expect(find.text('@alice'), findsOneWidget);
    expect(find.text(_networkText), findsOneWidget);

    contacts.readFailure = null;
    final gate = contacts.readGate = Completer<void>();
    await tester.tap(find.text('Retry'));
    await tester.pump();
    expect(find.text('Loading more'), findsOneWidget);
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('@alice'), findsOneWidget);
    expect(find.text('@bob'), findsOneWidget);
    expect(find.text('Load more'), findsNothing);
    expect(contacts.reads, [null, 'p2', 'p2']);
  });

  testWidgets('a long first page loads the next one near its end', (
    tester,
  ) async {
    final contacts = _with({
      null: BlockedPeoplePage(
        people: [
          for (var i = 0; i < 50; i += 1)
            BlockedPerson(userId: 'u-$i', handle: 'user$i'),
        ],
        nextCursor: 'p2',
      ),
      'p2': const BlockedPeoplePage(people: [_bob]),
    });
    await _pump(tester, contacts);
    expect(contacts.reads, [null]);
    await tester.scrollUntilVisible(find.text('@bob'), 400);
    expect(contacts.reads, [null, 'p2']);
  });

  testWidgets('an empty first page is not "nobody" while more follow', (
    tester,
  ) async {
    final contacts = _with(const {
      null: BlockedPeoplePage(people: [], nextCursor: 'p2'),
      'p2': BlockedPeoplePage(people: [_bob]),
    });
    await _pump(tester, contacts, settle: false);
    contacts.readGate = Completer<void>();
    await tester.pump();
    expect(_empty, findsNothing);
    contacts.readGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('@bob'), findsOneWidget);
  });

  testWidgets('Unblock starts once and removes the row after it succeeds', (
    tester,
  ) async {
    final contacts = _twoPeople();
    final gate = contacts.changeGate = Completer<void>();
    await _pump(tester, contacts);
    await tester.tap(_unblock('alice'));
    await tester.tap(_unblock('alice'));
    await tester.pump();
    expect(contacts.changes, ['unblock u-alice -']);
    expect(find.text('@alice'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
    expect(tester.widget<FilledButton>(_unblock('alice')).onPressed, isNull);
    expect(tester.widget<FilledButton>(_unblock('bob')).onPressed, isNotNull);

    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('@alice'), findsNothing);
    expect(find.text('@bob'), findsOneWidget);
    expect(find.text('Unblocked @alice.'), findsOneWidget);
    await tester.tap(_unblock('bob'));
    await tester.pumpAndSettle();
    expect(_empty, findsOneWidget);
  });

  testWidgets('a failed unblock says so and keeps the row usable', (
    tester,
  ) async {
    final contacts = _twoPeople()..changeFailure = _network;
    await _pump(tester, contacts);
    await tester.tap(_unblock('alice'));
    await tester.pumpAndSettle();
    expect(find.text(_networkText), findsOneWidget);
    expect(tester.widget<FilledButton>(_unblock('alice')).onPressed, isNotNull);
  });

  for (final (failure, text) in [
    (
      const RelayFailure(RelayErrorCode.notFound),
      "Couldn't unblock @alice. Try again.",
    ),
    (StateError('anything else'), "Couldn't unblock @alice. Try again."),
    (
      const RelayFailure(RelayErrorCode.rateLimited),
      'Too many attempts. Wait a moment and try again.',
    ),
    (
      const RelayFailure(RelayErrorCode.unauthorized),
      'Your session has ended. Sign in again.',
    ),
  ]) {
    testWidgets('a failed unblock names the person: $failure', (tester) async {
      await _pump(tester, _twoPeople()..changeFailure = failure);
      await tester.tap(_unblock('alice'));
      await tester.pumpAndSettle();
      expect(find.text(text), findsOneWidget);
      expect(find.text('@alice'), findsOneWidget);
    });
  }

  testWidgets('leaving while an unblock runs is no error', (tester) async {
    final contacts = _twoPeople();
    final gate = contacts.changeGate = Completer<void>();
    await _pump(tester, contacts);
    await tester.tap(_unblock('alice'));
    await tester.pump();
    await tester.pumpWidget(const SizedBox());
    gate.complete();
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  testWidgets('a screen reader hears whom a button unblocks', (tester) async {
    final semantics = tester.ensureSemantics();
    final contacts = _twoPeople();
    contacts.changeGate = Completer<void>();
    await _pump(tester, contacts);
    final row = find.ancestor(
      of: find.text('@alice'),
      matching: find.byType(MergeSemantics),
    );
    expect(
      tester.getSemantics(row),
      isSemantics(label: '@alice\nUnblock', isButton: true, hasTapAction: true),
    );
    await tester.tap(_unblock('alice'));
    await tester.pump();
    expect(
      tester.getSemantics(row),
      isSemantics(
        label: '@alice\nUnblock',
        value: 'In progress',
        isEnabled: false,
        hasEnabledState: true,
        hasTapAction: false,
      ),
    );
    semantics.dispose();
  });

  testWidgets('a long name stays above Unblock at 320 dp and 200% text', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(320, 640)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final handle = 'm' * 32;
    await _pump(
      tester,
      _with({
        null: BlockedPeoplePage(
          people: [BlockedPerson(userId: 'u-long', handle: handle)],
        ),
      }),
      textScaler: doubleTextScaler,
    );
    expect(
      tester.getBottomLeft(find.text('@$handle')).dy,
      lessThanOrEqualTo(tester.getTopLeft(find.text('Unblock')).dy),
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('every state fits at 200% text on a small phone', (tester) async {
    tester.view
      ..physicalSize = const Size(360, 640)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final wide = BlockedPerson(userId: 'u-m', handle: 'm' * 32);
    final contacts = _with({
      null: BlockedPeoplePage(people: [wide], nextCursor: 'p2'),
    });
    await _pump(tester, contacts, textScaler: doubleTextScaler);
    expect(tester.takeException(), isNull);
    contacts.readFailure = _network;
    // Near its end the list loads more by itself; here that fails.
    await tester.scrollUntilVisible(find.text(_networkText), 100);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);

    await tester.pumpWidget(const SizedBox());
    await _pump(tester, contacts, textScaler: doubleTextScaler);
    expect(find.text('Retry'), findsOneWidget);
    expect(tester.takeException(), isNull);

    await tester.pumpWidget(const SizedBox());
    await _pump(tester, FakeContactsRepository(), textScaler: doubleTextScaler);
    expect(_empty, findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
