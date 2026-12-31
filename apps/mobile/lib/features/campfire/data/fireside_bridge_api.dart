import '../../../bridge/generated/api/chat.dart' as bridge_chat;
import '../../../bridge/generated/api/together.dart' as bridge;

/// Seam over the generated Fireside calls, so the repository can be tested
/// without `RustLib` (UIA-015).
abstract class FiresideBridgeApi {
  bridge.FiresideQuestion question(String day);

  Future<bridge.FiresideResult> answer({
    required String conversationId,
    required String day,
    required bridge.FiresideChoice choice,
  });

  Future<bridge.FiresideAnswers> answers({
    required String conversationId,
    required String day,
  });

  /// What changes in the chats.
  Stream<bridge_chat.ChatChangeEvent> changes();
}

class FrbFiresideBridgeApi implements FiresideBridgeApi {
  const FrbFiresideBridgeApi();

  @override
  bridge.FiresideQuestion question(String day) =>
      bridge.firesideQuestion(day: day);

  @override
  Future<bridge.FiresideResult> answer({
    required String conversationId,
    required String day,
    required bridge.FiresideChoice choice,
  }) => bridge.firesideAnswer(
    conversationId: conversationId,
    day: day,
    choice: choice,
  );

  @override
  Future<bridge.FiresideAnswers> answers({
    required String conversationId,
    required String day,
  }) => bridge.firesideAnswers(conversationId: conversationId, day: day);

  @override
  Stream<bridge_chat.ChatChangeEvent> changes() =>
      bridge_chat.chatChangesStream();
}
