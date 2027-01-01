import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_app_bar.dart';
import '../../../../core/ui/components/relay_avatar_button.dart';
import '../../../../core/ui/components/relay_bottom_inset.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_card_slice.dart';
import '../../../../core/ui/components/relay_chat_row.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_fab.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_status_icon.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';
import '../../domain/message_card.dart';
import '../chat_extras.dart';
import '../widgets/chat_connection_banner.dart';
import '../../../../core/ui/feedback/copy_username.dart';
import '../widgets/credentials_unsaved_banner.dart';
import '../widgets/peer_name.dart';
import '../widgets/storage_recovery_banner.dart';

/// Chats, the signed-in home (`design/14` §1): chats by latest activity
/// under the connection banner, the avatar that opens You and the New chat
/// FAB (UIA-039). It is the root, so back exits the app.
class ChatsScreen extends ConsumerStatefulWidget {
  const ChatsScreen({
    super.key,
    this.onSignOut,
    this.credentialsUnsaved,
    this.showYou = true,
  });

  /// Whether the You avatar button is shown in the app bar.
  final bool showYou;

  /// Offered next to a local storage error.
  final VoidCallback? onSignOut;

  /// Non-blocking warning flag when rotated credentials failed to persist.
  final ValueListenable<bool>? credentialsUnsaved;

  @override
  ConsumerState<ChatsScreen> createState() => _ChatsScreenState();
}

class _ChatsScreenState extends ConsumerState<ChatsScreen> {
  bool _fabExtended = true;

  /// Scrolling down collapses the FAB to its icon; scrolling up extends it.
  bool _onScroll(UserScrollNotification notification) {
    final extended = switch (notification.direction) {
      ScrollDirection.reverse => false,
      ScrollDirection.forward => true,
      ScrollDirection.idle => _fabExtended,
    };
    if (extended != _fabExtended) setState(() => _fabExtended = extended);
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final count = ref.watch(
      conversationsProvider.select((state) => state.whenData((v) => v.length)),
    );
    final myHandle = ref.watch(myHandleProvider.select((state) => state.value));
    final hasChats = (count.value ?? 0) > 0;
    return Scaffold(
      appBar: RelayAppBar(
        title: Text(l10n.navigationChats),
        actions: [
          if (widget.showYou) ...[
            RelayAvatarButton(
              handle: myHandle,
              tooltip: l10n.youTitle,
              onPressed: () => pushOnce(context, AppRoutes.youName),
            ),
            const SizedBox(width: RelaySpacing.sm),
          ],
        ],
      ),
      // One hero when empty: the empty state's button, not the FAB.
      floatingActionButton: hasChats
          ? Padding(
              padding: EdgeInsets.only(bottom: relayBottomInset(context)),
              child: RelayFab(
                label: l10n.actionNewChat,
                icon: Icons.add_comment_rounded,
                extended: _fabExtended,
                onPressed: () => pushOnce(context, AppRoutes.newChatName),
              ),
            )
          : null,
      body: SafeArea(
        bottom: !hasChats || count.hasError || relayBottomInset(context) == 0,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const ChatConnectionBanner(),
            CredentialsUnsavedBanner(unsaved: widget.credentialsUnsaved),
            const StorageRecoveryBanner(),
            Expanded(
              child: count.when(
                loading: () => RelayLoadingView(label: l10n.chatsLoading),
                error: (error, _) => _ChatsError(
                  key: ObjectKey(error),
                  error: error,
                  onSignOut: widget.onSignOut,
                ),
                data: (length) => length == 0
                    ? _NoChats(myHandle: myHandle)
                    : NotificationListener<UserScrollNotification>(
                        onNotification: _onScroll,
                        child: _ConversationList(length: length),
                      ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _NoChats extends ConsumerWidget {
  const _NoChats({required this.myHandle});

  final String? myHandle;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final handle = myHandle;
    final today = ref.watch(chatExtrasProvider)?.today(context);
    final empty = RelayEmptyView(
      illustration: RelayIllustrationKind.emptyChats,
      title: handle == null
          ? l10n.chatsEmptyTitle
          : l10n.chatsEmptyTitleNamed(handle),
      message: l10n.chatsEmptyBody,
      action: RelayButton(
        label: l10n.actionStartChat,
        icon: Icons.add_comment_rounded,
        size: RelayButtonSize.large,
        onPressed: () => pushOnce(context, AppRoutes.newChatName),
      ),
    );
    return Center(
      child: SingleChildScrollView(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: today == null
              ? empty
              : Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: RelaySpacing.lg,
                      ),
                      child: today,
                    ),
                    empty,
                  ],
                ),
        ),
      ),
    );
  }
}

class _ChatsError extends ConsumerStatefulWidget {
  const _ChatsError({super.key, required this.error, required this.onSignOut});

  final Object error;
  final VoidCallback? onSignOut;

  @override
  ConsumerState<_ChatsError> createState() => _ChatsErrorState();
}

class _ChatsErrorState extends ConsumerState<_ChatsError> {
  bool _canReset = false;
  bool _busy = false;
  bool _running = false;
  RelayFailure? _resetFailure;

  @override
  void initState() {
    super.initState();
    if (widget.error is RelayFailure &&
        (widget.error as RelayFailure).code == RelayErrorCode.storage) {
      _checkReset();
    }
  }

  Future<void> _checkReset() async {
    final canReset = await ref.read(localDataResetProvider).available();
    if (mounted) setState(() => _canReset = canReset);
  }

  Future<void> _confirmReset() async {
    if (_busy) return;
    setState(() => _busy = true);
    final reset = ref.read(localDataResetProvider);
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.actionResetLocalData,
      body: l10n.resetLocalDataBody,
      confirmLabel: l10n.actionReset,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!mounted) return;
    if (confirmed) {
      // The dialog said so: unsent text doesn't survive a reset, not even one
      // that is interrupted and finished later (ADR-043).
      ref.invalidate(composerProvider);
      setState(() => _running = true);
      try {
        await reset.run();
        if (mounted) {
          ref.invalidate(conversationsProvider);
          ref.invalidate(myHandleProvider);
        }
      } on RelayFailure catch (failure) {
        if (mounted) setState(() => _resetFailure = failure);
      } on Object {
        if (mounted) {
          setState(
            () => _resetFailure = const RelayFailure(RelayErrorCode.storage),
          );
        }
      }
    }
    if (mounted) {
      setState(() {
        _busy = false;
        _running = false;
      });
    }
  }

  Future<void> _confirmSignOut(VoidCallback signOut) async {
    if (_busy) return;
    setState(() => _busy = true);
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.signOutTitle,
      body: l10n.signOutBody,
      confirmLabel: l10n.actionSignOut,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (mounted) setState(() => _busy = false);
    if (confirmed) signOut();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final error = _resetFailure ?? widget.error;
    // Before the engine is wired (tests, early boot) there is nothing to
    // retry.
    if (error is UnimplementedError) {
      return Center(
        child: SingleChildScrollView(
          child: RelayErrorView(
            title: l10n.chatUnavailable,
            message: l10n.chatUnavailableBody,
          ),
        ),
      );
    }
    final failure = error is RelayFailure
        ? error
        : const RelayFailure(RelayErrorCode.internal);
    final signOut = widget.onSignOut;
    return Center(
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            RelayErrorView(
              message: relayFailureText(l10n, failure),
              onRetry: !_busy && relayFailureRetryable(failure)
                  ? () {
                      ref.invalidate(conversationsProvider);
                      ref.invalidate(myHandleProvider);
                    }
                  : null,
            ),
            if (_canReset)
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.xl,
                ),
                child: OutlinedButtonTheme(
                  data: OutlinedButtonThemeData(
                    style: OutlinedButton.styleFrom(
                      foregroundColor: Theme.of(context).colorScheme.error,
                    ),
                  ),
                  child: RelayButton(
                    label: l10n.actionResetLocalData,
                    variant: RelayButtonVariant.outlined,
                    loading: _running,
                    onPressed: _busy ? null : _confirmReset,
                  ),
                ),
              ),
            if (failure.code == RelayErrorCode.storage && signOut != null)
              RelayButton(
                label: l10n.actionSignOut,
                variant: RelayButtonVariant.text,
                onPressed: _busy ? null : () => _confirmSignOut(signOut),
              ),
          ],
        ),
      ),
    );
  }
}

class _ConversationList extends ConsumerWidget {
  const _ConversationList({required this.length});

  final int length;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final today = ref.watch(chatExtrasProvider)?.today(context);
    final before = today == null ? 0 : 1;
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: RelayLayout.listWidth),
        child: ListView.builder(
          padding: EdgeInsets.only(
            top: RelaySpacing.xs,
            left: RelaySpacing.lg,
            right: RelaySpacing.lg,
            // Over the bar the button would cover the last chat for good.
            bottom:
                relayBottomScrollPadding(context) +
                RelaySize.fab +
                RelaySpacing.xl,
          ),
          itemCount: length + before,
          itemBuilder: (context, row) {
            if (row < before) {
              return Padding(
                padding: const EdgeInsets.only(bottom: RelaySpacing.lg),
                child: today,
              );
            }
            final index = row - before;
            return RelayCardSlice(
              index: index,
              length: length,
              child: _ChatRowItem(index: index),
            );
          },
        ),
      ),
    );
  }
}

/// One row, rebuilt only when its own conversation changes (UID-030).
class _ChatRowItem extends ConsumerWidget {
  const _ChatRowItem({required this.index});

  final int index;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final item = ref.watch(
      conversationsProvider.select(
        (state) => state.value?.elementAtOrNull(index),
      ),
    );
    if (item == null) return const SizedBox.shrink();
    final l10n = AppLocalizations.of(context);
    final locale = Localizations.localeOf(context);
    final handle = peerName(l10n, item.peerHandle, deleted: item.peerDeleted);
    final time = relayTimestampLabel(
      item.lastActivityAt,
      locale: locale,
      use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
      yesterdayLabel: l10n.uiYesterday,
    );
    final kind = _kindOf(item);
    final preview =
        item.draftPreview ??
        _cardLine(l10n, item.lastMessageCard) ??
        item.lastMessagePreview ??
        '';
    final spokenPreview = switch (kind) {
      RelayPreviewKind.self => l10n.uiPreviewSelf(preview),
      RelayPreviewKind.parked => l10n.uiMessageRemoved,
      RelayPreviewKind.failed => l10n.uiNotSent,
      RelayPreviewKind.draft => l10n.uiPreviewDraft(preview),
      RelayPreviewKind.none => l10n.chatRowNoMessages,
      RelayPreviewKind.peer => preview,
    };
    return RelayChatRow(
      handle: item.peerHandle,
      peerDeleted: item.peerDeleted,
      title: shownName(context, handle),
      preview: kind == RelayPreviewKind.none ? l10n.chatRowNoMessages : preview,
      previewKind: kind,
      previewStatus: switch (item.previewState) {
        ChatPreviewState.pending => RelayMessageStatus.pending,
        ChatPreviewState.sent => RelayMessageStatus.sent,
        ChatPreviewState.failed => RelayMessageStatus.failed,
        ChatPreviewState.none => null,
      },
      time: time,
      unreadCount: item.unreadCount,
      semanticsLabel: l10n.chatRowSemantics(
        handle,
        item.unreadCount,
        time,
        spokenPreview,
      ),
      onTap: () => pushOnce(
        context,
        AppRoutes.conversationName,
        pathParameters: {AppRoutes.conversationIdParam: item.id},
      ),
      onLongPress: item.peerDeleted ? null : () => _showActions(context, item),
    );
  }

  /// A card in a few words; its text has a line for the app only (ADR-075).
  static String? _cardLine(AppLocalizations l10n, MessageCard? card) =>
      switch (card) {
        null => null,
        PuzzleCard() => l10n.chatCardPuzzle,
        SharedReminderCard(:final text) => l10n.chatCardReminder(text),
        ReminderFinishedCard(:final text) => l10n.chatCardReminderDone(text),
        PickCard() => l10n.firesideTitle,
      };

  /// A draft is there only when the engine wants it shown (ADR-061). A failed
  /// send replaces the preview, whoever's message it previews.
  static RelayPreviewKind _kindOf(ConversationItem item) {
    if (item.draftPreview != null) return RelayPreviewKind.draft;
    if (item.previewState == ChatPreviewState.failed) {
      return RelayPreviewKind.failed;
    }
    return switch (item.previewKind) {
      ChatPreviewKind.none => RelayPreviewKind.none,
      ChatPreviewKind.self => RelayPreviewKind.self,
      ChatPreviewKind.peer => RelayPreviewKind.peer,
      ChatPreviewKind.parked => RelayPreviewKind.parked,
    };
  }

  static void _showActions(BuildContext context, ConversationItem item) {
    final peerHandle = item.peerHandle;
    final l10n = AppLocalizations.of(context);
    final navigator = Navigator.of(context, rootNavigator: true);
    RelayHaptics.selection();
    RelaySheet.show<void>(
      navigator.context,
      title: shownName(context, '@$peerHandle'),
      child: RelaySettingsRow(
        title: l10n.actionCopyUsername,
        icon: Icons.content_copy_rounded,
        onTap: () {
          navigator.pop();
          copyUsername(context, peerHandle);
        },
      ),
    );
  }
}
