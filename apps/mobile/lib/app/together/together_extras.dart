import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/l10n/app_localizations.dart';
import '../../features/chat/application/conversation_controller.dart';
import '../../features/chat/domain/message_card.dart';
import '../../features/chat/presentation/chat_extras.dart';
import '../../features/reminders/application/reminders_providers.dart';
import '../../features/reminders/domain/reminder_models.dart';
import '../../features/reminders/presentation/widgets/new_reminder_sheet.dart';
import '../../features/reminders/presentation/widgets/reminder_card.dart';
import '../../features/reminders/presentation/widgets/reminders_tile.dart';
import '../router/routes.dart';

class TogetherExtras implements ChatExtras {
  const TogetherExtras();

  static T _read<T>(BuildContext context, T Function(ProviderContainer) read) =>
      read(ProviderScope.containerOf(context, listen: false));

  @override
  Widget today(BuildContext context) =>
      RemindersTile(onTap: () => context.pushNamed(AppRoutes.remindersName));

  @override
  bool shows(MessageCard card) => true;

  @override
  Widget card(
    BuildContext context, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  }) => switch (card) {
    SharedReminderCard() => Consumer(
      builder: (context, ref, _) => ReminderCard(
        offer: ReminderOffer(
          id: card.reminderId,
          text: card.text,
          dueAt: card.dueAt,
          conversationId: conversationId,
        ),
        sentByMe: senderIsMe,
        peerHandle: ref.watch(
          chatPeerProvider(conversationId)
              .select((peer) => peer.value?.handle ?? ''),
        ),
      ),
    ),
    ReminderFinishedCard(:final text) => ReminderDoneCard(text: text),
  };

  @override
  bool canCopy(
    WidgetRef ref, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  }) => true;

  @override
  void watchChat(WidgetRef ref, String conversationId) {
    ref.watch(refusedRemindersProvider(conversationId).select((_) => null));
  }

  @override
  List<ChatExtraAction> actions(BuildContext context, String conversationId) =>
      [
        ChatExtraAction(
          label: AppLocalizations.of(context).remindersNew,
          icon: Icons.notifications_none_rounded,
          onTap: () => _newReminder(context, conversationId),
        ),
      ];

  @override
  void remindMe(BuildContext context, String conversationId, String text) =>
      _newReminder(context, conversationId, message: text);

  @override
  bool get canRemind => true;

  static void _newReminder(
    BuildContext context,
    String conversationId, {
    String? message,
  }) {
    final chat = _read(context, (container) {
      final peer = container.read(chatPeerProvider(conversationId)).value;
      final contact = container
          .read(conversationSummaryProvider(conversationId))
          .value
          ?.contactState;
      if (peer == null) return null;
      return ReminderChat(
        conversationId: conversationId,
        peerHandle: peer.handle,
        canShare:
            !peer.deleted &&
            contact?.blockedByMe != true &&
            contact?.endedByMe != true,
      );
    });
    unawaited(NewReminderSheet.show(context, chat: chat, message: message));
  }
}
