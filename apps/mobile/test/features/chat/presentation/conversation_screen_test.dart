import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeChatRepository repository) => [
  chatRepositoryProvider.overrideWithValue(repository),
];

void main() {
  testWidgets('conversation shows its loading state', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
        overrides: overrides(_PendingChatRepository()),
      ),
    );
    await tester.pump();

    expect(find.byType(CircularProgressIndicator), findsWidgets);
  });

  testWidgets('conversation shows its empty state', (tester) async {
    final repository = FakeChatRepository()..messages = {'c-1': const []};
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('No chats yet'), findsOneWidget);
  });

  testWidgets('conversation shows its error state', (tester) async {
    final repository = _FailingChatRepository();
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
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
  });

  testWidgets('conversation renders messages with the newest anchored below', (
    tester,
  ) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-new',
            text: 'Newest',
            at: DateTime(2026, 12, 9, 9, 42),
          ),
          message(
            id: 'm-old',
            mine: false,
            text: 'Older',
            at: DateTime(2026, 12, 9, 9, 41),
          ),
          message(
            id: 'm-yesterday',
            mine: false,
            text: 'Yesterday',
            at: DateTime(2026, 12, 8, 20, 0),
          ),
        ],
      };
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Newest'), findsOneWidget);
    expect(find.text('Older'), findsOneWidget);
    expect(find.text('Yesterday'), findsOneWidget);
    // The reversed list keeps the newest message at the bottom of the viewport.
    expect(
      tester.getCenter(find.text('Newest')).dy,
      greaterThan(tester.getCenter(find.text('Older')).dy),
    );
    // One divider per day, and the list is anchored at the newest message.
    expect(find.text('Wednesday, December 9, 2026'), findsOneWidget);
    expect(find.text('Tuesday, December 8, 2026'), findsOneWidget);
  });

  testWidgets('a sent message goes from pending to sent', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {'c-1': const []}
      ..sendGate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(
      find.widgetWithText(TextField, 'Message'),
      'Hello there',
    );
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    expect(find.byIcon(Icons.schedule_rounded), findsOneWidget);
    expect(find.byIcon(Icons.check_rounded), findsNothing);

    repository.sendGate!.complete();
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.check_rounded), findsOneWidget);
  });

  testWidgets('a failed message retries when tapped', (tester) async {
    final repository = FakeChatRepository()
      ..messages = {
        'c-1': [
          message(
            id: 'm-failed',
            text: 'Not sent yet',
            status: ChatMessageStatus.failed,
          ),
        ],
      };
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Tap to retry'), findsOneWidget);
    await tester.tap(find.text('Tap to retry'));
    await tester.pumpAndSettle();

    expect(repository.retryCalls, 1);
    expect(find.text('Tap to retry'), findsNothing);
  });

  testWidgets('the send button is enabled only for text', (tester) async {
    final repository = FakeChatRepository()..messages = {'c-1': const []};
    await tester.pumpWidget(
      relayTestApp(
        const ConversationScreen(conversationId: 'c-1', peerHandle: 'alice'),
        overrides: overrides(repository),
      ),
    );
    await tester.pumpAndSettle();

    IconButton button() => tester.widget<IconButton>(
      find.ancestor(
        of: find.byTooltip('Send'),
        matching: find.byType(IconButton),
      ),
    );
    expect(button().onPressed, isNull);

    await tester.enterText(find.widgetWithText(TextField, 'Message'), '   ');
    await tester.pump();
    expect(button().onPressed, isNull);

    await tester.enterText(find.widgetWithText(TextField, 'Message'), 'Hello');
    await tester.pump();
    expect(button().onPressed, isNotNull);
  });
}

/// Holds the message stream open so the loading state stays on screen.
class _PendingChatRepository extends FakeChatRepository {
  @override
  Stream<List<ChatMessage>> watchMessages(String conversationId) =>
      Completer<List<ChatMessage>>().future.asStream();
}

class _FailingChatRepository extends FakeChatRepository {
  @override
  Stream<List<ChatMessage>> watchMessages(String conversationId) async* {
    throw const RelayFailure(RelayErrorCode.network);
  }
}
