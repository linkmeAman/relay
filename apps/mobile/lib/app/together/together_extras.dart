import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/errors/relay_error_text.dart';
import '../../core/errors/relay_failure.dart';
import '../../core/l10n/app_localizations.dart';
import '../../core/ui/components/relay_sheet.dart';
import '../../core/ui/components/relay_snackbar.dart';
import '../../core/ui/formatting/relay_shown_name.dart';
import '../../core/ui/navigation/push_once.dart';
import '../../features/campfire/application/campfire_providers.dart';
import '../../features/campfire/application/campfire_share.dart';
import '../../features/campfire/application/fireside_providers.dart';
import '../../features/campfire/data/campfire_repository.dart';
import '../../features/campfire/domain/campfire_game.dart';
import '../../features/campfire/domain/fireside_models.dart';
import '../../features/campfire/presentation/campfire_routes.dart';
import '../../features/campfire/presentation/widgets/camp_square.dart';
import '../../features/campfire/presentation/widgets/campfire_card.dart';
import '../../features/campfire/presentation/widgets/campfire_tile.dart';
import '../../features/campfire/presentation/widgets/fireside_card.dart';
import '../../features/campfire/presentation/widgets/fireside_sheet.dart';
import '../../features/chat/application/chat_providers.dart';
import '../../features/chat/application/conversation_controller.dart';
import '../../features/chat/domain/message_card.dart';
import '../../features/chat/presentation/chat_extras.dart';
import '../../features/reminders/application/reminders_providers.dart';
import '../../features/reminders/domain/reminder_models.dart';
import '../../features/reminders/presentation/widgets/new_reminder_sheet.dart';
import '../../features/reminders/presentation/widgets/reminder_card.dart';
import '../../features/reminders/presentation/widgets/reminders_tile.dart';
import '../router/routes.dart';
import 'today_strip.dart';

/// The person's own solved game of a puzzle that a chat shows; null while it
/// is not solved.
final _ownGameProvider = FutureProvider.autoDispose
    .family<CampfireGame?, String>((ref, puzzleId) async {
      final game = await ref.watch(campfireRepositoryProvider).open(puzzleId);
      return game.isSolved ? game : null;
    }, retry: (_, _) => null);

/// Puts Campfire and the reminders into the chats. Phones without alarms get
/// Campfire only; a reminder is an ordinary message there.
class TogetherExtras implements ChatExtras {
  const TogetherExtras({required this.reminders});

  final bool reminders;

  static T _read<T>(BuildContext context, T Function(ProviderContainer) read) =>
      read(ProviderScope.containerOf(context, listen: false));

  static Future<void> _play(BuildContext context, String puzzleId) async {
    final container = ProviderScope.containerOf(context, listen: false);
    await pushOnce(
      context,
      CampfireRoutes.name,
      pathParameters: {CampfireRoutes.puzzleParam: puzzleId},
    );
    // Solved in between: a card then shows both times.
    container.invalidate(_ownGameProvider(puzzleId));
  }

  @override
  Widget today(BuildContext context) => TodayStrip(
    tiles: [
      const CampfireTile(),
      if (reminders)
        RemindersTile(onTap: () => pushOnce(context, AppRoutes.remindersName)),
    ],
  );

  @override
  bool shows(MessageCard card) =>
      reminders || card is PuzzleCard || card is PickCard;

  @override
  Widget card(
    BuildContext context, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  }) => switch (card) {
    PuzzleCard() => _PuzzleCard(
      conversationId: conversationId,
      card: card,
      senderIsMe: senderIsMe,
    ),
    PickCard() => _PickCard(
      conversationId: conversationId,
      card: card,
      senderIsMe: senderIsMe,
    ),
    SharedReminderCard() => Consumer(
      builder: (context, ref, _) {
        final peer = ref.watch(
          chatPeerProvider(conversationId).select((peer) => peer.value),
        );
        return ReminderCard(
          offer: ReminderOffer(
            id: card.reminderId,
            text: card.text,
            dueAt: card.dueAt,
            conversationId: conversationId,
          ),
          sentByMe: senderIsMe,
          peerHandle: peer?.handle,
          peerDeleted: peer?.deleted ?? false,
        );
      },
    ),
    ReminderFinishedCard(:final text) => ReminderDoneCard(text: text),
  };

  @override
  bool canCopy(
    WidgetRef ref, {
    required String conversationId,
    required MessageCard card,
    required bool senderIsMe,
  }) => switch (card) {
    PickCard(:final day) when !senderIsMe => ref.watch(
      firesideAnswersProvider((
        conversationId: conversationId,
        day: day,
      )).select((answers) => !answers.hasError && answers.value?.mine != null),
    ),
    _ => true,
  };

  @override
  void watchChat(WidgetRef ref, String conversationId) => ref
    ..watch(refusedRemindersProvider(conversationId).select((_) => null))
    // Read by [actions].
    ..watch(campfireTodayProvider.select((_) => null))
    ..watch(firesideTodayProvider.select((_) => null))
    ..listen(
      messageWindowProvider(conversationId).select((w) => w.value?.items),
      (previous, next) {
        if (previous != null && next != null && previous != next) {
          ref.read(firesideChatSignalProvider(conversationId).notifier).bump();
        }
      },
    );

  @override
  List<ChatExtraAction> actions(BuildContext context, String conversationId) {
    final l10n = AppLocalizations.of(context);
    final (today, canShare) = _read(context, (container) {
      final id = container.read(campfireDailyIdProvider)();
      final game = container.read(campfireTodayProvider).value;
      final chat = _known(
        container.read(conversationSummaryProvider(conversationId)),
      );
      return (
        id,
        game != null &&
            game.puzzleId == id &&
            game.isSolved &&
            chat != null &&
            _takesMessages(chat),
      );
    });
    return [
      if (reminders)
        ChatExtraAction(
          label: l10n.remindersNew,
          icon: Icons.notifications_none_rounded,
          onTap: () => _newReminder(context, conversationId),
        ),
      if (canShare)
        ChatExtraAction(
          label: l10n.togetherShareToday,
          icon: campfireIcon,
          onTap: () {
            final current = _read(
              context,
              (c) => c.read(campfireDailyIdProvider)(),
            );
            unawaited(
              current == today
                  ? _shareHere(context, conversationId, current)
                  : _play(context, current),
            );
          },
        )
      else
        ChatExtraAction(
          label: l10n.togetherPlayToday,
          icon: campfireIcon,
          onTap: () => unawaited(
            _play(
              context,
              _read(context, (c) => c.read(campfireDailyIdProvider)()),
            ),
          ),
        ),
      ChatExtraAction(
        label: l10n.firesideTitle,
        icon: Icons.help_outline_rounded,
        onTap: () => unawaited(_fireside(context, conversationId)),
      ),
    ];
  }

  @override
  void remindMe(BuildContext context, String conversationId, String text) =>
      _newReminder(context, conversationId, message: text);

  @override
  bool get canRemind => reminders;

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

  static Future<void> _fireside(BuildContext context, String conversationId) =>
      RelaySheet.show<void>(
        context,
        title: AppLocalizations.of(context).firesideTitle,
        draggable: false,
        child: Consumer(
          builder: (context, ref, _) {
            final chatState = _firesideChatState(context, ref, conversationId);
            return FiresideSheet(
              conversationId: conversationId,
              peerName: chatState.peerName,
              canAnswer: chatState.canAnswer,
            );
          },
        ),
      );

  static ({String? peerName, bool canAnswer}) _firesideChatState(
    BuildContext context,
    WidgetRef ref,
    String conversationId,
  ) {
    final l10n = AppLocalizations.of(context);
    final peer = ref.watch(
      chatPeerProvider(conversationId).select((peer) => peer.value),
    );
    final summaryAsync = ref.watch(conversationSummaryProvider(conversationId));
    final summary = summaryAsync.isLoading || summaryAsync.retrying
        ? null
        : summaryAsync.value;
    return (
      peerName: peer == null
          ? null
          : peer.deleted
          ? l10n.deletedUser
          : shownName(context, '@${peer.handle}'),
      canAnswer: summary == null || _takesMessages(summary),
    );
  }

  /// The chat, or null while it is being read and after a failed read.
  static ConversationItem? _known(AsyncValue<ConversationItem?> chat) =>
      chat.isLoading || chat.retrying || chat.hasError ? null : chat.value;

  /// Whether something can be sent into [chat].
  static bool _takesMessages(ConversationItem chat) =>
      !chat.peerDeleted &&
      chat.contactState?.blockedByMe != true &&
      chat.contactState?.endedByMe != true;

  static Future<void> _shareHere(
    BuildContext context,
    String conversationId,
    String puzzleId,
  ) async {
    final picker = _read(
      context,
      (container) => container.read(campfireChatPickerProvider),
    );
    try {
      await picker?.share(conversationId, puzzleId);
    } on Object catch (error) {
      if (!context.mounted) return;
      RelaySnackbar.show(
        context,
        message: relayFailureText(
          AppLocalizations.of(context),
          error is RelayFailure
              ? error
              : const RelayFailure(RelayErrorCode.internal),
        ),
      );
    }
  }
}

class _PuzzleCard extends ConsumerWidget {
  const _PuzzleCard({
    required this.conversationId,
    required this.card,
    required this.senderIsMe,
  });

  final String conversationId;
  final PuzzleCard card;
  final bool senderIsMe;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final peer = ref.watch(
      chatPeerProvider(conversationId).select((peer) => peer.value),
    );
    return CampfireCard(
      puzzleId: card.puzzleId,
      sender: senderIsMe
          ? null
          : peer == null
          ? l10n.firesideThem
          : peer.deleted
          ? l10n.deletedUser
          : shownName(context, '@${peer.handle}'),
      seconds: card.seconds,
      hints: card.hints,
      mine: senderIsMe
          ? null
          : ref.watch(_ownGameProvider(card.puzzleId)).value,
      onPlay: () => unawaited(TogetherExtras._play(context, card.puzzleId)),
    );
  }
}

class _PickCard extends ConsumerWidget {
  const _PickCard({
    required this.conversationId,
    required this.card,
    required this.senderIsMe,
  });

  final String conversationId;
  final PickCard card;
  final bool senderIsMe;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final chatState = TogetherExtras._firesideChatState(
      context,
      ref,
      conversationId,
    );
    return FiresideCard(
      conversationId: conversationId,
      day: card.day,
      choice: switch (card.choice) {
        PickChoice.first => FiresidePick.first,
        PickChoice.second => FiresidePick.second,
      },
      senderIsMe: senderIsMe,
      peerName: chatState.peerName,
      canAnswer: chatState.canAnswer,
    );
  }
}
