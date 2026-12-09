import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar_button.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_connection_banner.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_fab.dart';
import '../../../../core/ui/components/relay_list_tile.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';

/// Chats, the signed-in home (`design/12` §1): conversations by last
/// activity under the connection banner, the avatar that opens You and the
/// New chat FAB (UIA-018, UIA-039). It is the root, so back exits the app.
class ChatsScreen extends ConsumerWidget {
  const ChatsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final connection = ref.watch(connectionStatusProvider);
    final conversations = ref.watch(conversationsProvider);
    return RelayScaffold(
      title: l10n.chatsTitle,
      width: RelayContentWidth.list,
      scroll: false,
      actions: [
        RelayAvatarButton(
          handle: null,
          tooltip: l10n.youTitle,
          onPressed: () => context.pushNamed(AppRoutes.youName),
        ),
      ],
      floatingActionButton: RelayFab(
        label: l10n.actionNewChat,
        icon: Icons.add_comment_rounded,
        onPressed: () => context.pushNamed(AppRoutes.newChatName),
      ),
      topBanner: RelayConnectionBanner(
        connected: connection.connected,
        offlineFor: connection.offlineFor,
        message: l10n.connectionBanner,
      ),
      child: conversations.when(
        loading: () => RelayLoadingView(label: l10n.chatsTitle),
        error: (error, stackTrace) => error is UnimplementedError
            ? _ComingSoon(l10n: l10n)
            : _ChatsError(error: error),
        data: (items) => items.isEmpty
            ? _NoChats(l10n: l10n)
            : _ConversationList(conversations: items),
      ),
    );
  }
}

class _ComingSoon extends StatelessWidget {
  const _ComingSoon({required this.l10n});

  final AppLocalizations l10n;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: RelayEmptyView(
            icon: Icons.forum_outlined,
            title: l10n.chatUnavailable,
            message: l10n.chatUnavailableBody,
          ),
        ),
      ),
    );
  }
}

class _NoChats extends StatelessWidget {
  const _NoChats({required this.l10n});

  final AppLocalizations l10n;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: RelayEmptyView(
            icon: Icons.chat_bubble_outline,
            title: l10n.chatsEmpty,
            message: l10n.chatsEmptyBody,
            action: RelayButton(
              label: l10n.actionStartChat,
              icon: Icons.add,
              onPressed: () => context.pushNamed(AppRoutes.newChatName),
            ),
          ),
        ),
      ),
    );
  }
}

class _ChatsError extends ConsumerWidget {
  const _ChatsError({required this.error});

  final Object error;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final retryable = relayFailureRetryable(error);
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              RelayBanner(
                message: relayFailureText(
                  l10n,
                  error is RelayFailure
                      ? error as RelayFailure
                      : const RelayFailure(RelayErrorCode.internal),
                ),
                kind: RelayBannerKind.error,
              ),
              if (retryable) ...[
                const SizedBox(height: RelaySpacing.md),
                RelayButton(
                  label: l10n.actionRetry,
                  onPressed: () => ref.invalidate(conversationsProvider),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _ConversationList extends StatelessWidget {
  const _ConversationList({required this.conversations});

  final List<ConversationItem> conversations;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final locale = Localizations.localeOf(context);
    return ListView.builder(
      itemCount: conversations.length,
      itemBuilder: (context, index) {
        final conversation = conversations[index];
        return RelayListTile(
          handle: conversation.peerHandle,
          title: '@${conversation.peerHandle}',
          subtitle: conversation.lastMessagePreview,
          time: relayTimestampLabel(
            conversation.lastActivityAt,
            locale: locale,
          ),
          badge: conversation.unreadCount == 0
              ? null
              : Semantics(
                  label: l10n.unreadMessages(conversation.unreadCount),
                  child: Badge(label: Text('${conversation.unreadCount}')),
                ),
          onTap: () => context.pushNamed(
            AppRoutes.conversationName,
            pathParameters: {AppRoutes.conversationIdParam: conversation.id},
          ),
        );
      },
    );
  }
}
