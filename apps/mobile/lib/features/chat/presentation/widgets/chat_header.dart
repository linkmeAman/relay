import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/contact_action_controller.dart';
import '../../application/conversation_controller.dart';
import 'block_actions.dart';
import 'copy_username.dart';
import 'peer_name.dart';
import 'report_person.dart';

/// The peer's avatar and "@handle", one button that opens the info page of the
/// chat (`design/14` §3.1). Empty while the name loads. Only the title "Chat"
/// when this device doesn't hold the chat or can't read it: there is nothing
/// to open then.
class ChatHeader extends ConsumerWidget {
  const ChatHeader({super.key, required this.conversationId});

  final String conversationId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final peer = ref.watch(chatPeerProvider(conversationId));
    if (peer.isLoading) return const SizedBox.shrink();
    final identity = peer.value;
    if (identity == null) return Text(l10n.conversationFallbackTitle);
    return Align(
      // The rest of the bar stays free of taps.
      alignment: AlignmentDirectional.centerStart,
      child: Semantics(
        container: true,
        button: true,
        label: l10n.chatInfoForName(
          peerName(l10n, identity.handle, deleted: identity.deleted),
        ),
        child: InkWell(
          onTap: () => _openInfo(context, conversationId),
          borderRadius: BorderRadius.circular(RelayRadius.pill),
          child: ExcludeSemantics(
            child: ConstrainedBox(
              constraints: const BoxConstraints(minHeight: RelaySize.touch),
              child: Padding(
                padding: const EdgeInsetsDirectional.only(
                  start: RelaySpacing.xs,
                  end: RelaySpacing.sm,
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    RelayAvatar(
                      handle: identity.deleted ? null : identity.handle,
                      size: RelayAvatarSize.md,
                    ),
                    const SizedBox(width: RelaySpacing.md),
                    Flexible(
                      child: Text(
                        shownName(
                          context,
                          peerName(
                            l10n,
                            identity.handle,
                            deleted: identity.deleted,
                          ),
                        ),
                        // A cut belongs at the end of the name.
                        textDirection: TextDirection.ltr,
                      ),
                    ),
                    const SizedBox(width: RelaySpacing.xs),
                    Icon(
                      Icons.chevron_right_rounded,
                      size: RelaySize.iconDense,
                      color: Theme.of(context).colorScheme.onSurfaceVariant,
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

enum _ChatOption { info, copyUsername, block, unblock, report }

/// The three-dot button of a chat and its sheet (`design/14` §3.1). It is there
/// exactly when [ChatHeader] is a button.
class ChatOptionsButton extends ConsumerWidget {
  const ChatOptionsButton({super.key, required this.conversationId});

  final String conversationId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final handle = ref.watch(chatPeerProvider(conversationId)).value;
    if (handle == null) return const SizedBox.shrink();
    return RelayIconButton(
      icon: Icons.more_vert_rounded,
      tooltip: AppLocalizations.of(context).moreChatOptions,
      onPressed: () => _show(context, ref),
    );
  }

  Future<void> _show(BuildContext context, WidgetRef ref) async {
    if (!_isChatOnTop(context, conversationId)) return;
    final l10n = AppLocalizations.of(context);
    final option = await RelaySheet.show<_ChatOption>(
      context,
      title: l10n.chatOptionsTitle,
      child: Consumer(
        builder: (sheet, ref, _) {
          final deleted =
              ref.watch(chatPeerProvider(conversationId)).value?.deleted ??
              false;
          final contact = ref.watch(chatContactProvider(conversationId));
          final busy = ref.watch(contactActionProvider(conversationId));
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              RelaySettingsRow(
                title: l10n.chatInfoTitle,
                icon: Icons.info_outline_rounded,
                onTap: () => _choose(sheet, _ChatOption.info),
              ),
              if (!deleted)
                RelaySettingsRow(
                  title: l10n.actionCopyUsername,
                  icon: Icons.content_copy_rounded,
                  onTap: () => _choose(sheet, _ChatOption.copyUsername),
                ),
              if (contact != null && contact.canChange)
                ContactBlockRow(
                  blockedByMe: contact.blockedByMe,
                  busy: busy,
                  onTap: () => _choose(
                    sheet,
                    contact.blockedByMe
                        ? _ChatOption.unblock
                        : _ChatOption.block,
                  ),
                ),
              if (ref.watch(chatCanReportProvider(conversationId)))
                ReportPersonRow(
                  onTap: () => _choose(sheet, _ChatOption.report),
                ),
            ],
          );
        },
      ),
    );
    if (!context.mounted) return;
    switch (option) {
      case _ChatOption.info:
        _openInfo(context, conversationId);
      case _ChatOption.copyUsername:
        await copyPeerUsername(context, ref, conversationId);
      case _ChatOption.block || _ChatOption.unblock:
        // Only what was chosen: the state can have changed meanwhile.
        final contact = ref.read(chatContactProvider(conversationId));
        if (contact != null &&
            contact.canChange &&
            contact.blockedByMe == (option == _ChatOption.unblock)) {
          await changeBlocked(context, ref, conversationId, contact);
        }
      case _ChatOption.report:
        await reportPerson(context, ref, conversationId);
      case null:
    }
  }

  /// Closes the sheet once: a second quick tap must not close the chat.
  static void _choose(BuildContext sheet, _ChatOption option) {
    if (ModalRoute.of(sheet)?.isCurrent ?? false) {
      Navigator.of(sheet).pop(option);
    }
  }
}

/// Opens the info page over the chat, once: only while the chat is on top.
///
/// The router knows about a push at once, the navigator only a frame later. The
/// result of the push is of no use here, because after a refresh of the router
/// it never comes.
void _openInfo(BuildContext context, String conversationId) {
  final router = GoRouter.maybeOf(context);
  if (router == null || !_isChatOnTop(context, conversationId)) return;
  unawaited(
    router.pushNamed<void>(
      AppRoutes.chatInfoName,
      pathParameters: {AppRoutes.conversationIdParam: conversationId},
    ),
  );
}

/// Whether neither a page nor a sheet lies over the chat, nor is about to.
bool _isChatOnTop(BuildContext context, String conversationId) {
  if (!(ModalRoute.of(context)?.isCurrent ?? true)) return false;
  final top = GoRouter.maybeOf(context)?.state;
  return top == null ||
      top.name == AppRoutes.conversationName &&
          top.pathParameters[AppRoutes.conversationIdParam] == conversationId;
}
