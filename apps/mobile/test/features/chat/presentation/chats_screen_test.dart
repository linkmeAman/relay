import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:intl/intl.dart' hide TextDirection;
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_fab.dart';
import 'package:relay/core/ui/components/relay_status_icon.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';

import '../../../core/ui/components/harness.dart' show usePhone;
import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/chat_fakes.dart';
import '../../../support/chat_info_fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeChatRepository repository) => [
  chatRepositoryProvider.overrideWithValue(repository),
];

Future<void> pumpChats(
  WidgetTester tester,
  FakeChatRepository repository, {
  VoidCallback? onSignOut,
  TextScaler textScaler = TextScaler.noScaling,
  bool alwaysUse24HourFormat = false,
  ThemeData? theme,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      ChatsScreen(onSignOut: onSignOut),
      overrides: overrides(repository),
      textScaler: textScaler,
      alwaysUse24HourFormat: alwaysUse24HourFormat,
      theme: theme,
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  // Some tests format a time before the app has loaded the date formats.
  setUpAll(() => initializeDateFormatting('en'));

  for (final theme in [
    AppTheme.forLook(RelayLook.fresh),
    AppTheme.forLook(RelayLook.pop),
  ]) {
    testWidgets(
      'deleted_message_semantics preview at 200% in ${theme.brightness}',
      (tester) async {
        final repository = FakeChatRepository()
          ..conversations = [
            conversation(
              peerHandle: 'hidden',
              peerDeleted: true,
              preview: null,
              kind: PreviewKind.parked,
              unread: 1,
            ),
          ];
        await pumpChats(
          tester,
          repository,
          textScaler: doubleTextScaler,
          theme: theme,
        );
        expect(find.text('Message deleted'), findsOneWidget);
        expect(find.textContaining('hidden'), findsNothing);
        final row = tester.widget<RelayChatRow>(find.byType(RelayChatRow));
        expect(row.semanticsLabel, contains('Message deleted'));
        expect(row.semanticsLabel, contains('1 unread message'));
        expect(row.semanticsLabel, isNot(contains('hidden')));
        expect(row.onLongPress, isNull);
        final avatar = find.descendant(
          of: find.byType(RelayChatRow),
          matching: find.byType(RelayAvatar),
        );
        expect(tester.widget<RelayAvatar>(avatar).handle, isNull);
      },
    );
  }

  testWidgets('deleted_peer_menu keeps the open sheet for the old username', (
    tester,
  ) async {
    final repository = FakeChatRepository();
    await pumpChats(tester, repository);
    await tester.longPress(find.byType(RelayChatRow));
    await tester.pumpAndSettle();
    expect(find.text('Copy username'), findsOneWidget);

    repository.setConversations([
      conversation(peerHandle: 'hidden', peerDeleted: true),
    ]);
    await tester.pumpAndSettle();
    expect(find.text('Copy username'), findsOneWidget);
    expect(find.text('@alice'), findsOneWidget);
    await tester.tapAt(const Offset(10, 10));
    await tester.pumpAndSettle();
    expect(find.text('Deleted user'), findsOneWidget);
    expect(find.textContaining('hidden'), findsNothing);
    expect(
      tester.widget<RelayChatRow>(find.byType(RelayChatRow)).onLongPress,
      isNull,
    );
  });

  testWidgets('deleted_chat_list and stale_ui_after_event', (tester) async {
    final repository = FakeChatRepository();
    await pumpChats(tester, repository);
    repository.setConversations([
      conversation(
        peerHandle: 'hidden',
        peerDeleted: true,
        preview: null,
        kind: PreviewKind.parked,
        unread: 2,
      ),
      conversation(
        id: 'c-2',
        peerHandle: 'hidden2',
        peerDeleted: true,
        preview: 'hello',
        kind: PreviewKind.self,
      ),
      conversation(
        id: 'c-3',
        peerHandle: 'hidden3',
        peerDeleted: true,
        state: PreviewState.failed,
      ),
    ]);
    await tester.pumpAndSettle();
    expect(find.text('Deleted user'), findsNWidgets(3));
    expect(find.text('Message deleted'), findsOneWidget);
    expect(find.text('Not sent'), findsOneWidget);
    expect(find.textContaining('hidden'), findsNothing);
    final row = tester.widget<RelayChatRow>(find.byType(RelayChatRow).first);
    expect(row.semanticsLabel, contains('Deleted user'));
    expect(row.semanticsLabel, contains('2 unread messages'));
    expect(row.semanticsLabel, contains('Message deleted'));
    expect(row.onLongPress, isNull);
    final rows = {
      for (final item in tester.widgetList<RelayChatRow>(
        find.byType(RelayChatRow),
      ))
        item.handle: item,
    };
    expect(rows['hidden2']!.semanticsLabel, contains('You: hello'));
    expect(rows['hidden3']!.semanticsLabel, contains('Not sent'));
    for (final item in rows.values) {
      expect(item.semanticsLabel, contains('Deleted user'));
      expect(item.semanticsLabel, isNot(contains(item.handle)));
      expect(item.onLongPress, isNull);
    }
  });

  // Ported unchanged.
  testWidgets('chats show the unavailable state before the engine is wired', (
    tester,
  ) async {
    await pumpChats(tester, FakeChatRepository()..unimplemented = true);

    expect(find.text('Chat is coming soon'), findsOneWidget);
  });

  testWidgets('chats show the loading state', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const ChatsScreen(),
        overrides: overrides(_PendingChatRepository()),
      ),
    );
    await tester.pump();

    expect(find.text('Loading your chats'), findsOneWidget);
  });

  // Ported: "chats show the empty state with a start action" (copy per
  // design/14 §1). The FAB is hidden so the start action is the one hero.
  testWidgets('chats show the empty state with a start action', (tester) async {
    await pumpChats(
      tester,
      FakeChatRepository()
        ..conversations = const []
        ..myHandle = null,
    );

    expect(find.text('No chats yet'), findsOneWidget);
    expect(find.text('Start a chat'), findsOneWidget);
    expect(find.byType(RelayFab), findsNothing);
  });

  testWidgets('the empty state welcomes you by username once known', (
    tester,
  ) async {
    await pumpChats(
      tester,
      FakeChatRepository()
        ..conversations = const []
        ..myHandle = 'asha',
    );

    expect(find.text('Welcome, @asha!'), findsOneWidget);
    expect(
      find.text(
        "Start a chat with a friend's username. Messages can wait to send "
        "while you're offline.",
      ),
      findsOneWidget,
    );
  });

  // Ported: "chats list shows handle, preview, time and unread badge". The
  // weekday is now the short one (design/11 §8).
  testWidgets('chats list shows handle, preview, time and unread badge', (
    tester,
  ) async {
    final earlier = DateTime.now().subtract(const Duration(days: 3));
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(peerHandle: 'alice', preview: 'See you at 12', unread: 2),
        conversation(
          id: 'c-2',
          peerHandle: 'bob',
          preview: 'Earlier',
          at: earlier,
        ),
      ];
    await pumpChats(tester, repository);

    expect(find.text('@alice'), findsOneWidget);
    expect(find.text('See you at 12'), findsOneWidget);
    expect(find.text('@bob'), findsOneWidget);
    expect(find.text(DateFormat.E('en').format(earlier)), findsOneWidget);
    expect(find.byType(RelayBadge), findsOneWidget);
    expect(find.text('2'), findsOneWidget);
  });

  testWidgets('a row is one node with the unread count in its label', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    final today = DateTime.now();
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(preview: 'See you at 12', unread: 2, at: today),
        conversation(id: 'c-2', peerHandle: 'bob', preview: 'Hi', at: today),
      ];
    await pumpChats(tester, repository);
    final time = DateFormat.jm('en').format(today);

    expect(
      find.bySemanticsLabel('@alice, 2 unread messages, $time, See you at 12'),
      findsOneWidget,
    );
    expect(find.bySemanticsLabel('@bob, $time, Hi'), findsOneWidget);
    handle.dispose();
  });

  for (final (use24Hour, time) in [(true, '20:15'), (false, '8:15\u202fPM')]) {
    final clock = use24Hour ? '24-hour' : '12-hour';
    testWidgets('a row shows and speaks the time on a $clock phone', (
      tester,
    ) async {
      final handle = tester.ensureSemantics();
      final now = DateTime.now();
      final repository = FakeChatRepository()
        ..conversations = [
          conversation(at: DateTime(now.year, now.month, now.day, 20, 15)),
        ];
      await pumpChats(tester, repository, alwaysUse24HourFormat: use24Hour);

      expect(find.text(time), findsOneWidget);
      expect(
        find.bySemanticsLabel('@alice, $time, See you at 12'),
        findsOneWidget,
      );
      handle.dispose();
    });
  }

  testWidgets('previews show each kind', (tester) async {
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(
          peerHandle: 'self_sent',
          preview: 'on my way',
          kind: PreviewKind.self,
          state: PreviewState.sent,
        ),
        conversation(
          id: 'c-2',
          peerHandle: 'self_pending',
          preview: 'queued',
          kind: PreviewKind.self,
          state: PreviewState.pending,
        ),
        conversation(
          id: 'c-3',
          peerHandle: 'failed',
          preview: 'never left',
          kind: PreviewKind.self,
          state: PreviewState.failed,
        ),
        conversation(
          id: 'c-4',
          peerHandle: 'parked',
          preview: null,
          kind: PreviewKind.parked,
          state: PreviewState.none,
        ),
        conversation(
          id: 'c-5',
          peerHandle: 'nobody_yet',
          preview: null,
          kind: PreviewKind.none,
          state: PreviewState.none,
        ),
      ];
    await pumpChats(tester, repository);

    expect(find.text('You: on my way'), findsOneWidget);
    expect(find.byIcon(Icons.check_rounded), findsOneWidget);
    expect(find.text('You: queued'), findsOneWidget);
    expect(find.byIcon(Icons.schedule_rounded), findsOneWidget);
    expect(find.text('Not sent'), findsOneWidget);
    expect(find.text('never left'), findsNothing);
    expect(find.text('You: never left'), findsNothing);
    expect(find.text('Message deleted'), findsOneWidget);
    expect(find.text('No messages yet'), findsOneWidget);
  });

  testWidgets('a draft shows its word and text, without a tick, until it is '
      'gone (ADR-061)', (tester) async {
    final chats = [
      conversation(id: 'c-2', peerHandle: 'bob', preview: 'Hi'),
      conversation(
        preview: 'on my way',
        kind: PreviewKind.self,
        state: PreviewState.pending,
      ),
    ];
    final repository = FakeChatRepository()
      ..conversations = chats
      ..drafts['c-1'] = 'see you';
    await pumpChats(tester, repository);
    List<(String, String?)> rows() => [
      for (final row in tester.widgetList<RelayChatRow>(
        find.byType(RelayChatRow),
      ))
        (row.title, row.time),
    ];
    final before = rows();
    expect(before.map((row) => row.$1), ['@bob', '@alice']);

    expect(find.text('Draft:'), findsOneWidget);
    expect(find.text('see you'), findsOneWidget);
    expect(find.text('You: on my way'), findsNothing);
    expect(find.byType(RelayStatusIcon), findsNothing);

    // Sent, emptied or signed out: the engine names no draft any more.
    repository
      ..drafts.clear()
      ..setConversations(chats);
    await tester.pumpAndSettle();
    expect(find.text('Draft:'), findsNothing);
    expect(find.text('You: on my way'), findsOneWidget);
    expect(find.byIcon(Icons.schedule_rounded), findsOneWidget);
    expect(rows(), before);
  });

  testWidgets('a draft is read out once, in one sentence', (tester) async {
    final semantics = tester.ensureSemantics();
    final today = DateTime.now();
    final time = DateFormat.jm('en').format(today);
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(at: today),
        // Unread goes first, so the engine names no draft here.
        conversation(id: 'c-2', peerHandle: 'bob', unread: 2, at: today),
      ]
      ..drafts.addAll({'c-1': 'see you', 'c-2': 'never shown'});
    await pumpChats(tester, repository);

    expect(
      find.bySemanticsLabel('@alice, $time, Draft: see you'),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel('@bob, 2 unread messages, $time, See you at 12'),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(RegExp('Draft|see you|never')),
      findsOneWidget,
    );
    semantics.dispose();
  });

  // Ported: "the connecting banner waits two seconds offline"; offline now
  // says "Waiting for network…" (design/12 §5).
  testWidgets('the connection banner waits two seconds offline', (
    tester,
  ) async {
    final repository = FakeChatRepository()..phase = ConnectionPhase.offline;
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    expect(find.text('Waiting for network…'), findsNothing);

    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Waiting for network…'), findsNothing);

    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Waiting for network…'), findsOneWidget);

    repository.setPhase(ConnectionPhase.live);
    await tester.pump();
    expect(find.text('Waiting for network…'), findsNothing);
  });

  testWidgets('the banner names connecting and updating', (tester) async {
    final repository = FakeChatRepository()..phase = ConnectionPhase.connecting;
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Connecting…'), findsOneWidget);

    repository.setPhase(ConnectionPhase.updating);
    await tester.pump();
    expect(find.text('Updating…'), findsOneWidget);

    // An update requirement is the router's business, not the banner's.
    repository.setPhase(ConnectionPhase.updateRequired);
    await tester.pump();
    expect(find.text('Updating…'), findsOneWidget);
  });

  // A resync only a server update can finish is named as such, never as
  // "Updating…" (ADR-029, F12).
  testWidgets('the banner asks for a server update on reset_required', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..phase = ConnectionPhase.serverUpdateNeeded;
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));

    expect(
      find.text(
        'This server needs an update to finish syncing. '
        'Ask its owner to update it.',
      ),
      findsOneWidget,
    );
    expect(find.text('Updating…'), findsNothing);
    expect(find.byIcon(Icons.dns_rounded), findsOneWidget);
  });

  // ADR-040: after close 4012 the banner says what happened and is a button
  // that reconnects; it never signs out.
  testWidgets('the replaced banner reconnects on tap', (tester) async {
    final repository = FakeChatRepository()..phase = ConnectionPhase.replaced;
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    const label = 'This device connected elsewhere. Tap to reconnect.';
    expect(find.text(label), findsNothing);
    await tester.pump(const Duration(seconds: 2));
    // Let the strip finish sliding in.
    await tester.pumpAndSettle();
    expect(find.text(label), findsOneWidget);
    expect(find.byIcon(Icons.sync_disabled_rounded), findsOneWidget);

    final banner = find.ancestor(
      of: find.text(label),
      matching: find.byType(InkWell),
    );
    expect(tester.getSize(banner).height, greaterThanOrEqualTo(48));
    expect(
      tester.getSemantics(banner),
      matchesSemantics(
        label: label,
        isButton: true,
        isLiveRegion: true,
        isFocusable: true,
        hasTapAction: true,
        hasFocusAction: true,
        onTapHint: 'Reconnect',
      ),
    );

    await tester.tap(find.text(label));
    await tester.pump();
    expect(repository.reconnectCalls, 1);
    semantics.dispose();
  });

  testWidgets('the replaced banner survives 200% text', (tester) async {
    final repository = FakeChatRepository()..phase = ConnectionPhase.replaced;
    await tester.pumpWidget(
      relayTestApp(
        const ChatsScreen(),
        overrides: overrides(repository),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    const label = 'This device connected elsewhere. Tap to reconnect.';
    expect(find.text(label), findsOneWidget);
    await tester.tap(find.text(label));
    await tester.pump();
    expect(repository.reconnectCalls, 1);
  });

  // ADR-042, UID-023: after three rejected connections the banner says it
  // can't connect and is a Retry button; it never signs out or opens a modal.
  testWidgets('the connection-failed banner retries on tap', (tester) async {
    final repository = FakeChatRepository()
      ..phase = ConnectionPhase.connectionFailed;
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    const label = "Can't connect – Retry";
    expect(find.text(label), findsNothing);
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
    expect(find.text(label), findsOneWidget);
    expect(find.byIcon(Icons.sync_problem_rounded), findsOneWidget);
    expect(find.byType(Dialog), findsNothing);

    final banner = find.ancestor(
      of: find.text(label),
      matching: find.byType(InkWell),
    );
    expect(tester.getSize(banner).height, greaterThanOrEqualTo(48));
    expect(
      tester.getSemantics(banner),
      matchesSemantics(
        label: label,
        isButton: true,
        isLiveRegion: true,
        isFocusable: true,
        hasTapAction: true,
        hasFocusAction: true,
        onTapHint: 'Retry',
      ),
    );

    await tester.tap(find.text(label));
    await tester.pump();
    expect(repository.reconnectCalls, 1);
    semantics.dispose();
  });

  testWidgets('the connection-failed banner survives 200% text', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..phase = ConnectionPhase.connectionFailed;
    await tester.pumpWidget(
      relayTestApp(
        const ChatsScreen(),
        overrides: overrides(repository),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    const label = "Can't connect – Retry";
    expect(find.text(label), findsOneWidget);
    final banner = find.ancestor(
      of: find.text(label),
      matching: find.byType(InkWell),
    );
    expect(tester.getSize(banner).height, greaterThanOrEqualTo(48));
    await tester.tap(find.text(label));
    await tester.pump();
    expect(repository.reconnectCalls, 1);
  });

  // Ported unchanged.
  testWidgets('chat transport errors offer a retry', (tester) async {
    await pumpChats(tester, _FailingChatRepository(), onSignOut: () {});

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.text('Retry'), findsOneWidget);
    // Only a storage error offers sign out.
    expect(find.text('Sign out'), findsNothing);
  });

  testWidgets('a storage error adds sign out next to retry, and asks first', (
    tester,
  ) async {
    var signOuts = 0;
    await pumpChats(
      tester,
      _FailingChatRepository(const RelayFailure(RelayErrorCode.storage)),
      onSignOut: () => signOuts += 1,
    );

    expect(find.text('Retry'), findsOneWidget);
    final button = tester.widget<RelayButton>(
      find.widgetWithText(RelayButton, 'Sign out'),
    );
    button.onPressed!();
    button.onPressed!();
    await tester.pumpAndSettle();
    expect(signOuts, 0);
    expect(find.byType(AlertDialog), findsOneWidget);
    expect(find.text('Sign out of this device?'), findsOneWidget);
    expect(
      find.text(
        "You'll need your username and password to sign back in. "
        'Your chats stay on the server. '
        'Unsent text on this phone is removed.',
      ),
      findsOneWidget,
    );

    await tester.tap(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.text('Sign out'),
      ),
    );
    await tester.pumpAndSettle();
    expect(signOuts, 1);
  });

  testWidgets('cancelling sign out on a storage error does nothing', (
    tester,
  ) async {
    var signOuts = 0;
    await pumpChats(
      tester,
      _FailingChatRepository(const RelayFailure(RelayErrorCode.storage)),
      onSignOut: () => signOuts += 1,
    );

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();

    expect(signOuts, 0);
    expect(find.byType(AlertDialog), findsNothing);
    // The page still offers it.
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);
  });

  testWidgets('the sign-out question fits at 200% text', (tester) async {
    await pumpChats(
      tester,
      _FailingChatRepository(const RelayFailure(RelayErrorCode.storage)),
      onSignOut: () {},
      textScaler: doubleTextScaler,
    );
    await tester.ensureVisible(find.text('Sign out'));
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();

    expect(find.byType(AlertDialog), findsOneWidget);
    expect(find.text('Cancel'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a storage error shows at once and is not retried', (
    tester,
  ) async {
    final repository = _FailingChatRepository(
      const RelayFailure(RelayErrorCode.storage),
    );
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    expect(find.text('Retry'), findsOneWidget);
    await tester.pump(const Duration(minutes: 1));
    expect(repository.conversationReads, 1);
  });

  testWidgets('another failure is still retried by itself', (tester) async {
    final repository = _FailingChatRepository();
    await tester.pumpWidget(
      relayTestApp(const ChatsScreen(), overrides: overrides(repository)),
    );
    await tester.pump();
    expect(find.text('Loading your chats'), findsOneWidget);
    expect(repository.conversationReads, 1);
    await tester.pump(const Duration(milliseconds: 200));
    expect(repository.conversationReads, 2);
    await tester.pumpAndSettle();
  });

  testWidgets('reset is offered only for an eligible failed open', (
    tester,
  ) async {
    const label = 'Reset local data on this device';
    final repository = _FailingChatRepository(
      const RelayFailure(RelayErrorCode.storage),
    );
    await pumpChats(tester, repository);
    expect(find.text(label), findsNothing);
    expect(repository.resetEligibilityCalls, 1);

    final network = _FailingChatRepository()..resetAvailable = true;
    await pumpChats(tester, network);
    expect(find.text(label), findsNothing);
    expect(network.resetEligibilityCalls, 0);
  });

  testWidgets('cancel does nothing and confirmation runs once', (tester) async {
    const label = 'Reset local data on this device';
    final repository =
        _FailingChatRepository(const RelayFailure(RelayErrorCode.storage))
          ..resetAvailable = true
          ..resetGate = Completer<void>();
    await pumpChats(tester, repository);
    final button = tester.widget<RelayButton>(
      find.widgetWithText(RelayButton, label),
    );
    button.onPressed!();
    button.onPressed!();
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);
    expect(
      find.text(
        "Unsent messages and text, saved messages, reminders and this account's "
        'Campfire progress will be removed from this phone. Other messages are '
        'downloaded again from the server. If this device is full, free some '
        'space and try again first.',
      ),
      findsOneWidget,
    );
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(repository.resetCalls, 0);

    await tester.tap(find.text(label));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reset'));
    await tester.pump();
    expect(repository.resetCalls, 1);
    expect(find.text('Retry'), findsNothing);
    await tester.pump();
    expect(repository.resetCalls, 1);
    expect(repository.myHandleReads, 1);
    repository.resetGate!.complete();
    await tester.pumpAndSettle();
    // The handle stream ended with the failed open as well.
    expect(repository.myHandleReads, 2);
  });

  testWidgets('a confirmed reset removes unsent text, a cancelled one not', (
    tester,
  ) async {
    const label = 'Reset local data on this device';
    final repository = _FailingChatRepository(
      const RelayFailure(RelayErrorCode.storage),
    )..resetAvailable = true;
    await pumpChats(tester, repository);
    final container = ProviderScope.containerOf(
      tester.element(find.byType(ChatsScreen)),
    );
    // The chat was open: its box takes text once the stored one was read.
    final chat = container.listen(composerProvider('c-1'), (_, _) {});
    await tester.pumpAndSettle();
    container.read(composerProvider('c-1').notifier).edit('Half a thought');
    chat.close();
    await tester.pumpAndSettle();

    await tester.tap(find.text(label));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(container.read(composerProvider('c-1')).text, 'Half a thought');

    await tester.tap(find.text(label));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reset'));
    await tester.pumpAndSettle();
    expect(repository.resetCalls, 1);
    expect(container.read(composerProvider('c-1').exists), isFalse);
  });

  testWidgets('failed reset leaves a retryable storage error', (tester) async {
    final repository =
        _FailingChatRepository(const RelayFailure(RelayErrorCode.storage))
          ..resetAvailable = true
          ..resetFailure = const RelayFailure(RelayErrorCode.storage);
    await pumpChats(tester, repository);
    await tester.tap(find.text('Reset local data on this device'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Reset'));
    await tester.pumpAndSettle();
    expect(repository.resetCalls, 1);
    expect(find.text('Retry'), findsOneWidget);
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('Reset local data on this device'), findsOneWidget);
  });

  testWidgets('reset confirmation fits at 200% text', (tester) async {
    final repository = _FailingChatRepository(
      const RelayFailure(RelayErrorCode.storage),
    )..resetAvailable = true;
    await pumpChats(tester, repository, textScaler: doubleTextScaler);
    final reset = find.text('Reset local data on this device');
    await tester.ensureVisible(reset);
    await tester.tap(reset);
    await tester.pumpAndSettle();
    expect(find.text('Cancel'), findsOneWidget);
    expect(find.text('Reset'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('the last chat scrolls clear of the FAB', (tester) async {
    final repository = FakeChatRepository()
      ..conversations = [
        for (var index = 0; index < 30; index += 1)
          conversation(id: 'c-$index', peerHandle: 'friend_$index'),
      ];
    await pumpChats(tester, repository);
    await tester.drag(find.byType(ListView), const Offset(0, -5000));
    await tester.pumpAndSettle();
    final row = find.text('@friend_29');
    expect(row, findsOneWidget);
    expect(
      tester.getRect(row).bottom,
      lessThan(tester.getRect(find.byType(RelayFab)).top),
    );
  });

  testWidgets('the FAB collapses on scroll down and extends on scroll up', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..conversations = [
        for (var index = 0; index < 30; index += 1)
          conversation(id: 'c-$index', peerHandle: 'friend_$index'),
      ];
    await pumpChats(tester, repository);
    bool extended() => tester.widget<RelayFab>(find.byType(RelayFab)).extended;
    expect(extended(), isTrue);

    await tester.drag(find.byType(ListView), const Offset(0, -300));
    await tester.pumpAndSettle();
    expect(extended(), isFalse);

    await tester.drag(find.byType(ListView), const Offset(0, 100));
    await tester.pumpAndSettle();
    expect(extended(), isTrue);
  });

  testWidgets('long-press opens the copy sheet and copies the username', (
    tester,
  ) async {
    final copied = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied.add((call.arguments as Map)['text'] as String);
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await pumpChats(tester, FakeChatRepository());

    await tester.longPress(find.byType(RelayChatRow));
    await tester.pumpAndSettle();
    expect(find.text('@alice'), findsNWidgets(2));
    await tester.tap(find.text('Copy username'));
    await tester.pumpAndSettle();

    expect(copied, ['alice']);
    expect(find.text('Username copied.'), findsOneWidget);
  });

  testWidgets('a refused copy of the username is not called a success', (
    tester,
  ) async {
    captureClipboard(tester, refuse: true);
    await pumpChats(tester, FakeChatRepository());
    await tester.longPress(find.byType(RelayChatRow));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Copy username'));
    await tester.pumpAndSettle();

    expect(find.text("Couldn't copy username."), findsOneWidget);
    expect(find.text('Username copied.'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  group('with the fonts of a phone', () {
    setUpAll(loadGoldenFonts);

    testWidgets('chats survive 200% text', (tester) async {
      usePhone(tester, size: const Size(320, 640));
      final repository = FakeChatRepository()
        ..conversations = [
          conversation(preview: 'A preview long enough to wrap', unread: 12),
          conversation(id: 'c-2', peerHandle: 'bob'),
        ]
        ..drafts['c-2'] = 'I will bring the tickets';
      await pumpChats(tester, repository, textScaler: doubleTextScaler);

      expect(tester.takeException(), isNull);
      for (final text in ['@alice', '@bob', 'Draft:']) {
        final drawn = tester.renderObject<RenderParagraph>(find.text(text));
        expect(drawn.didExceedMaxLines, isFalse, reason: text);
        expect(
          drawn.size.width,
          greaterThanOrEqualTo(drawn.getMaxIntrinsicWidth(double.infinity)),
          reason: '$text stands on one line',
        );
      }
    });
  });

  testWidgets('right to left the @ stays in front of the name', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const Directionality(
          textDirection: TextDirection.rtl,
          child: ChatsScreen(),
        ),
        overrides: overrides(FakeChatRepository()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('\u2066@alice\u2069'), findsOneWidget);
    // Read out without the marks.
    expect(
      tester.widget<RelayChatRow>(find.byType(RelayChatRow)).semanticsLabel,
      startsWith('@alice, '),
    );
  });

  testWidgets('dismissing during clipboard copy does not pop ChatsScreen', (
    tester,
  ) async {
    final clipboardGate = Completer<void>();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          await clipboardGate.future;
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );

    await tester.pumpWidget(
      relayTestApp(
        Builder(
          builder: (context) => TextButton(
            onPressed: () => Navigator.of(context).push(
              MaterialPageRoute<void>(builder: (_) => const ChatsScreen()),
            ),
            child: const Text('Open chats'),
          ),
        ),
        overrides: overrides(FakeChatRepository()),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Open chats'));
    await tester.pumpAndSettle();
    expect(find.byType(ChatsScreen), findsOneWidget);

    await tester.longPress(find.byType(RelayChatRow));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Copy username'));
    await tester.pump();
    // Sheet was popped synchronously before the clipboard await; tapping
    // empty space where the sheet's scrim sat cannot dismiss another route.
    await tester.tapAt(const Offset(400, 150));
    await tester.pump();

    clipboardGate.complete();
    await tester.pumpAndSettle();

    expect(find.byType(ChatsScreen), findsOneWidget);
    expect(find.text('Username copied.'), findsOneWidget);
  });

  testWidgets('shows and clears non-blocking credentialsUnsaved warning (F8)', (
    tester,
  ) async {
    final unsaved = ValueNotifier<bool>(true);
    addTearDown(unsaved.dispose);

    await tester.pumpWidget(
      relayTestApp(
        ChatsScreen(credentialsUnsaved: unsaved),
        overrides: overrides(FakeChatRepository()),
      ),
    );
    await tester.pumpAndSettle();

    const warning =
        'Your sign-in could not be saved on this device; '
        'you may need to sign in again next time.';
    expect(find.text(warning), findsOneWidget);
    // Non-blocking: conversations remain visible.
    expect(find.text('@alice'), findsOneWidget);

    unsaved.value = false;
    await tester.pumpAndSettle();
    expect(find.text(warning), findsNothing);
    expect(find.text('@alice'), findsOneWidget);
  });

  group('storage recovery notice (F11)', () {
    testWidgets(
      'shows one-time non-blocking notice when rows were lost and dismisses',
      (tester) async {
        final repository = FakeChatRepository()
          ..outcome = const StorageOpenOutcome(
            recovered: true,
            pendingRestored: 1,
            pendingLost: 2,
          );
        await pumpChats(tester, repository);

        const notice =
            "Local chat storage was rebuilt. 2 unsent messages couldn't be "
            'recovered; an encrypted backup (.corrupt) was kept on this device.';
        expect(find.text(notice), findsOneWidget);
        // Non-blocking: conversations remain visible.
        expect(find.text('@alice'), findsOneWidget);

        await tester.tap(find.text('Dismiss'));
        await tester.pumpAndSettle();

        expect(find.text(notice), findsNothing);
        expect(find.text('@alice'), findsOneWidget);
        expect(repository.dismissRecoveryCalls, 1);
      },
    );

    testWidgets(
      'uses singular plural form for 1 lost row and survives 200% text',
      (tester) async {
        final repository = FakeChatRepository()
          ..outcome = const StorageOpenOutcome(
            recovered: true,
            pendingRestored: 0,
            pendingLost: 1,
          );
        await pumpChats(tester, repository, textScaler: doubleTextScaler);

        expect(tester.takeException(), isNull);
        expect(
          find.text(
            "Local chat storage was rebuilt. 1 unsent message couldn't be "
            'recovered; an encrypted backup (.corrupt) was kept on this device.',
          ),
          findsOneWidget,
        );
      },
    );

    testWidgets('shows info notice when rebuilt without lost pending rows', (
      tester,
    ) async {
      final repository = FakeChatRepository()
        ..outcome = const StorageOpenOutcome(
          recovered: true,
          pendingRestored: 3,
          pendingLost: 0,
        );
      await pumpChats(tester, repository);

      expect(
        find.text(
          'Local chat storage was repaired and your chats are syncing from the server.',
        ),
        findsOneWidget,
      );
      expect(find.text('@alice'), findsOneWidget);
    });
  });
}

/// Holds the list stream open so the loading state stays on screen.
class _PendingChatRepository extends FakeChatRepository {
  @override
  Stream<List<ConversationSummary>> watchConversations() =>
      const Stream<List<ConversationSummary>>.empty().asBroadcastStream();
}

class _FailingChatRepository extends FakeChatRepository {
  _FailingChatRepository([
    this.failure = const RelayFailure(RelayErrorCode.network),
  ]);

  final RelayFailure failure;
  int conversationReads = 0;
  int myHandleReads = 0;

  @override
  Stream<List<Never>> watchConversations() async* {
    conversationReads += 1;
    throw failure;
  }

  @override
  Stream<String?> watchMyHandle() {
    myHandleReads += 1;
    return super.watchMyHandle();
  }
}
