import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/message_card.dart';

/// One choice of the + button next to the message box.
class ChatExtraAction {
  const ChatExtraAction({
    required this.label,
    required this.icon,
    required this.onTap,
  });

  final String label;
  final IconData icon;

  /// Called after the sheet with the choices has closed.
  final VoidCallback onTap;
}

/// What other features add to the chats. Features don't know each other
/// (UIA-010), so `app/` puts them together behind this.
abstract interface class ChatExtras {
  /// Over the list of chats.
  Widget today(BuildContext context);

  /// Whether [card] is shown as one; otherwise its message stays a text.
  bool shows(MessageCard card);

  /// Shows [card] in place of the text of its message.
  Widget card(
    BuildContext context, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  });

  /// Whether the raw text behind [card] may be copied.
  bool canCopy(
    WidgetRef ref, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  });

  /// Called whenever an open chat builds, to keep what its cards remember.
  void watchChat(WidgetRef ref, String conversationId);

  /// The choices of the + button. [context] is the one of the chat.
  List<ChatExtraAction> actions(BuildContext context, String conversationId);

  /// Whether [remindMe] is offered.
  bool get canRemind;

  /// Makes a reminder from the text of a message.
  void remindMe(BuildContext context, String conversationId, String text);
}

/// Null when there is nothing to add; the chats then look as before.
final chatExtrasProvider = Provider<ChatExtras?>((ref) => null);
