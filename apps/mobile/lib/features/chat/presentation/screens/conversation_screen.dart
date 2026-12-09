import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_connection_banner.dart';
import '../../../../core/ui/components/relay_date_separator.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_message_bubble.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';

/// One-to-one conversation: timeline, older-message paging and the composer
/// (UID-027, UID-019, UID-020, UIA-029).
class ConversationScreen extends ConsumerStatefulWidget {
  const ConversationScreen({
    super.key,
    required this.conversationId,
    this.peerHandle,
  });

  final String conversationId;
  final String? peerHandle;

  @override
  ConsumerState<ConversationScreen> createState() => _ConversationScreenState();
}

class _ConversationScreenState extends ConsumerState<ConversationScreen> {
  final _scrollController = ScrollController();
  final _composer = TextEditingController();
  bool _loadingOlder = false;

  @override
  void initState() {
    super.initState();
    _scrollController.addListener(_onScroll);
  }

  @override
  void dispose() {
    _scrollController.removeListener(_onScroll);
    _scrollController.dispose();
    _composer.dispose();
    super.dispose();
  }

  /// The timeline is reversed, so the top is the end of the scroll extent and
  /// reaching it asks for one older page (UIA-029).
  void _onScroll() {
    if (_loadingOlder || !_scrollController.hasClients) return;
    if (_scrollController.position.extentAfter > RelaySpacing.xxl * 4) return;
    _loadingOlder = true;
    ref
        .read(chatActionsProvider)
        .loadOlder(widget.conversationId)
        .whenComplete(() => _loadingOlder = false);
  }

  Future<void> _send() async {
    final controller = ref.read(
      composerProvider(widget.conversationId).notifier,
    );
    _composer.clear();
    await controller.send();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final connection = ref.watch(connectionStatusProvider);
    final messages = ref.watch(messagesProvider(widget.conversationId));
    final composer = ref.watch(composerProvider(widget.conversationId));
    final peerHandle = widget.peerHandle ?? l10n.chatsTitle;
    final router = GoRouter.maybeOf(context);
    // Opened cold (a push deep link) there is nothing below this chat, so
    // back goes to Chats instead of leaving the app (`design/12` §4).
    final scaffold = Scaffold(
      appBar: AppBar(
        leading: router == null
            ? null
            : IconButton(
                tooltip: MaterialLocalizations.of(context).backButtonTooltip,
                icon: const Icon(Icons.arrow_back_rounded),
                onPressed: () => _back(router),
              ),
        title: Row(
          children: [
            RelayAvatar(handle: peerHandle, size: RelaySpacing.xl),
            const SizedBox(width: RelaySpacing.sm),
            Expanded(child: Text('@$peerHandle')),
          ],
        ),
      ),
      body: SafeArea(
        child: Column(
          children: [
            RelayConnectionBanner(
              connected: connection.connected,
              offlineFor: connection.offlineFor,
              message: l10n.connectionBanner,
            ),
            if (composer.failure != null)
              Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.lg,
                  vertical: RelaySpacing.sm,
                ),
                child: RelayBanner(
                  message: relayFailureText(l10n, composer.failure!),
                  kind: RelayBannerKind.error,
                ),
              ),
            Expanded(
              child: messages.when(
                loading: () => RelayLoadingView(label: l10n.chatsTitle),
                error: (error, stackTrace) => RelayErrorView(
                  message: relayFailureText(
                    l10n,
                    error is RelayFailure
                        ? error
                        : const RelayFailure(RelayErrorCode.internal),
                  ),
                ),
                data: (items) => items.isEmpty
                    ? RelayEmptyView(
                        icon: Icons.chat_bubble_outline,
                        title: l10n.chatsEmpty,
                        message: l10n.chatsEmptyBody,
                      )
                    : _Timeline(
                        messages: items,
                        controller: _scrollController,
                        peerHandle: peerHandle,
                        onRetry: (clientMessageId) => ref
                            .read(
                              composerProvider(widget.conversationId).notifier,
                            )
                            .retry(clientMessageId),
                      ),
              ),
            ),
            _Composer(
              controller: _composer,
              conversationId: widget.conversationId,
              sending: composer.sending,
              onSend: _send,
            ),
          ],
        ),
      ),
    );
    if (router == null) return scaffold;
    return PopScope(
      canPop: router.canPop(),
      onPopInvokedWithResult: (didPop, result) {
        if (!didPop) router.goNamed(AppRoutes.chatsName);
      },
      child: scaffold,
    );
  }

  void _back(GoRouter router) {
    if (router.canPop()) {
      router.pop();
    } else {
      router.goNamed(AppRoutes.chatsName);
    }
  }
}

class _Timeline extends StatelessWidget {
  const _Timeline({
    required this.messages,
    required this.controller,
    required this.peerHandle,
    required this.onRetry,
  });

  final List<MessageItem> messages;
  final ScrollController controller;
  final String peerHandle;
  final ValueChanged<String> onRetry;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final locale = Localizations.localeOf(context);
    // Newest first, rendered bottom-up so the list stays anchored there
    // (UID-027). A day divider precedes the first message of each day.
    final rows = <Widget>[];
    for (var index = 0; index < messages.length; index += 1) {
      final message = messages[index];
      rows.add(
        Padding(
          key: ValueKey(message.id),
          padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
          child: RelayMessageBubble(
            text: message.text,
            time: relayClockLabel(message.sentAt, locale: locale),
            outgoing: message.senderIsMe,
            parked: message.parked,
            status: _statusOf(message.state),
            statusLabel: _statusLabel(l10n, message.state),
            retryLabel: l10n.messageTapToRetry,
            removedLabel: l10n.messageRemoved,
            senderLabel: message.senderIsMe ? null : peerHandle,
            onRetry: message.state == MessageState.failed
                ? () => onRetry(message.clientMessageId)
                : null,
          ),
        ),
      );
      final older = index + 1 < messages.length ? messages[index + 1] : null;
      if (older == null || !_sameDay(older.sentAt, message.sentAt)) {
        rows.add(
          RelayDateSeparator(
            label: relayDayLabel(message.sentAt, locale: locale),
          ),
        );
      }
    }
    return ListView.builder(
      controller: controller,
      reverse: true,
      padding: const EdgeInsets.symmetric(
        horizontal: RelaySpacing.lg,
        vertical: RelaySpacing.md,
      ),
      itemCount: rows.length,
      itemBuilder: (context, index) => Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: rows[index],
        ),
      ),
    );
  }

  static bool _sameDay(DateTime a, DateTime b) =>
      a.toLocal().year == b.toLocal().year &&
      a.toLocal().month == b.toLocal().month &&
      a.toLocal().day == b.toLocal().day;

  static RelayMessageStatus _statusOf(MessageState status) {
    return switch (status) {
      MessageState.pending => RelayMessageStatus.pending,
      MessageState.sent => RelayMessageStatus.sent,
      MessageState.delivered => RelayMessageStatus.delivered,
      MessageState.read => RelayMessageStatus.read,
      MessageState.failed => RelayMessageStatus.failed,
    };
  }

  static String _statusLabel(AppLocalizations l10n, MessageState status) {
    return switch (status) {
      MessageState.pending => l10n.messageStatusPending,
      MessageState.sent => l10n.messageStatusSent,
      MessageState.delivered => l10n.messageStatusDelivered,
      MessageState.read => l10n.messageStatusRead,
      MessageState.failed => l10n.messageStatusFailed,
    };
  }
}

class _Composer extends ConsumerStatefulWidget {
  const _Composer({
    required this.controller,
    required this.conversationId,
    required this.sending,
    required this.onSend,
  });

  final TextEditingController controller;
  final String conversationId;
  final bool sending;
  final Future<void> Function() onSend;

  @override
  ConsumerState<_Composer> createState() => _ComposerState();
}

class _ComposerState extends ConsumerState<_Composer> {
  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final draft = ref.watch(
      composerProvider(widget.conversationId).select((state) => state.draft),
    );
    final canSend = draft.trim().isNotEmpty && !widget.sending;
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        RelaySpacing.lg,
        RelaySpacing.sm,
        RelaySpacing.lg,
        RelaySpacing.md,
      ),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              Expanded(
                child: RelayTextField(
                  label: l10n.composerHint,
                  controller: widget.controller,
                  keyboardType: TextInputType.multiline,
                  textInputAction: TextInputAction.newline,
                  onChanged: ref
                      .read(composerProvider(widget.conversationId).notifier)
                      .setDraft,
                ),
              ),
              const SizedBox(width: RelaySpacing.sm),
              IconButton.filled(
                tooltip: l10n.actionSend,
                onPressed: canSend ? widget.onSend : null,
                icon: widget.sending
                    ? const SizedBox.square(
                        dimension: RelaySpacing.lg,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      )
                    : const Icon(Icons.send),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
