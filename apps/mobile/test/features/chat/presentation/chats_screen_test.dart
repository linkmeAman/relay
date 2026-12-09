import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeChatRepository repository) => [
  chatRepositoryProvider.overrideWithValue(repository),
];

void main() {
  testWidgets('chats show the unavailable state before the engine is wired', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(body: ChatsScreen()),
        overrides: overrides(FakeChatRepository()..unimplemented = true),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Chat is coming soon'), findsOneWidget);
  });

  testWidgets('chats show the empty state with a start action', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(body: ChatsScreen()),
        overrides: overrides(FakeChatRepository()..conversations = const []),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('No chats yet'), findsOneWidget);
    expect(find.text('Start chat'), findsOneWidget);
  });

  testWidgets('chats list shows handle, preview, time and unread badge', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..conversations = [
        conversation(peerHandle: 'alice', preview: 'See you at 12', unread: 2),
        conversation(
          id: 'c-2',
          peerHandle: 'bob',
          preview: 'Earlier',
          at: DateTime(2026, 12, 7, 9, 0),
        ),
      ];
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(body: ChatsScreen()),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('@alice'), findsOneWidget);
    expect(find.text('See you at 12'), findsOneWidget);
    expect(find.text('@bob'), findsOneWidget);
    expect(find.text('Monday'), findsOneWidget);
    expect(find.byType(Badge), findsOneWidget);
  });

  testWidgets('the connecting banner waits two seconds offline', (
    tester,
  ) async {
    final repository = FakeChatRepository()..phase = ConnectionPhase.offline;
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(body: ChatsScreen()),
        overrides: overrides(repository),
      ),
    );
    await tester.pump();
    expect(find.text('Connecting…'), findsNothing);

    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Connecting…'), findsNothing);

    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Connecting…'), findsOneWidget);

    repository.setPhase(ConnectionPhase.live);
    await tester.pump();
    expect(find.text('Connecting…'), findsNothing);
  });

  testWidgets('chat transport errors offer a retry', (tester) async {
    final repository = _FailingChatRepository();
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(body: ChatsScreen()),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.text('Retry'), findsOneWidget);
  });
}

class _FailingChatRepository extends FakeChatRepository {
  @override
  Stream<List<Never>> watchConversations() async* {
    throw const RelayFailure(RelayErrorCode.network);
  }
}
