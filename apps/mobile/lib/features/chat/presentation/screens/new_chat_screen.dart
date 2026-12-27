import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_card_slice.dart';
import '../../../../core/ui/components/relay_chat_row.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_search_field.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/feedback/copy_username.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/validation/relay_validators.dart';
import '../../application/chat_providers.dart';
import '../../application/new_chat_controller.dart';
import '../widgets/peer_name.dart';

/// New chat (`design/14` §2): finds a friend by exact username as you type,
/// then opens the chat in place of this screen (UIA-039).
class NewChatScreen extends ConsumerStatefulWidget {
  const NewChatScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  ConsumerState<NewChatScreen> createState() => _NewChatScreenState();
}

class _NewChatScreenState extends ConsumerState<NewChatScreen> {
  final _handle = TextEditingController();

  @override
  void dispose() {
    _handle.dispose();
    super.dispose();
  }

  /// Handles are lower-case, so the field lower-cases as you type. Edits are
  /// ignored while a chat is opening so the field stays aligned with it.
  void _onChanged(String value) {
    final current = ref.read(newChatProvider);
    if (current case NewChatFound(:final handle, opening: true)) {
      _handle.value = TextEditingValue(
        text: handle,
        selection: TextSelection.collapsed(offset: handle.length),
      );
      return;
    }
    final lowered = RelayValidators.lowercasedHandle(value);
    if (lowered != value) {
      _handle.value = TextEditingValue(
        text: lowered,
        selection: TextSelection.collapsed(offset: lowered.length),
      );
    }
    ref.read(newChatProvider.notifier).query(lowered);
  }

  Future<void> _open() async {
    final conversationId = await ref.read(newChatProvider.notifier).open();
    if (!mounted || conversationId == null) return;
    // Replaces New chat, so back from the chat returns to Chats
    // (`design/12` §4).
    context.pushReplacementNamed(
      AppRoutes.conversationName,
      pathParameters: {AppRoutes.conversationIdParam: conversationId},
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(newChatProvider);
    final theme = Theme.of(context);
    final opening = state is NewChatFound && state.opening;
    final myHandle = ref.watch(myHandleProvider).value;
    return RelayScaffold(
      title: l10n.newChatTitle,
      width: RelayContentWidth.list,
      topBanner: widget.topBanner,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelaySearchField(
            controller: _handle,
            hint: l10n.newChatSearchHint,
            prefixText: '@',
            enabled: !opening,
            onChanged: _onChanged,
            onSubmitted: (_) => _open(),
          ),
          if (state is NewChatInvalid)
            Padding(
              padding: const EdgeInsets.only(
                left: RelaySpacing.lg,
                top: RelaySpacing.xs,
                right: RelaySpacing.lg,
              ),
              child: Semantics(
                liveRegion: true,
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Icon(
                      Icons.error_rounded,
                      size: RelaySize.iconStatus,
                      color: theme.colorScheme.error,
                    ),
                    const SizedBox(width: RelaySpacing.xs),
                    Expanded(
                      child: Text(
                        l10n.validationHandleInvalid,
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: theme.colorScheme.error,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          const SizedBox(height: RelaySpacing.lg),
          _Body(state: state, onOpen: _open),
          if (myHandle != null) ...[
            const SizedBox(height: RelaySpacing.xl),
            RelaySection(
              children: [
                RelaySettingsRow(
                  title: l10n.newChatYourUsername,
                  subtitle: shownName(context, '@$myHandle'),
                  icon: Icons.alternate_email_rounded,
                ),
                RelaySettingsRow(
                  title: l10n.actionCopyUsername,
                  icon: Icons.content_copy_rounded,
                  onTap: () {
                    final current = ref.read(myHandleProvider).value;
                    if (current != null) {
                      copyUsername(context, current);
                    } else {
                      RelaySnackbar.show(
                        context,
                        message: l10n.usernameCopyFailed,
                      );
                    }
                  },
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

class _Body extends ConsumerWidget {
  const _Body({required this.state, required this.onOpen});

  final NewChatState state;
  final VoidCallback onOpen;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    return switch (state) {
      NewChatIdle() => Padding(
        padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
        child: Text(
          l10n.newChatHelp,
          style: theme.textTheme.bodyMedium?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
      ),
      NewChatTyping() || NewChatInvalid() => const SizedBox.shrink(),
      NewChatSearching(:final handle) => RelayLoadingView(
        label: l10n.newChatSearching(handle),
        compact: true,
      ),
      NewChatFound(:final handle, :final opening) => RelayCardSlice(
        index: 0,
        length: 1,
        child: Stack(
          alignment: AlignmentDirectional.centerEnd,
          children: [
            RelayChatRow(
              handle: handle,
              title: shownName(context, '@$handle'),
              preview: l10n.newChatTapToStart,
              semanticsLabel: '@$handle, ${l10n.newChatTapToStart}',
              onTap: opening ? null : onOpen,
            ),
            if (opening)
              const Padding(
                padding: EdgeInsetsDirectional.only(end: RelaySpacing.lg),
                child: SizedBox.square(
                  dimension: RelaySize.spinner,
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
              ),
          ],
        ),
      ),
      NewChatSelf() => RelayEmptyView(
        illustration: RelayIllustrationKind.noResult,
        title: l10n.newChatSelfTitle,
        message: l10n.newChatSelfBody,
      ),
      NewChatNotFound(:final handle) => RelayEmptyView(
        illustration: RelayIllustrationKind.noResult,
        title: l10n.newChatNotFoundTitle(handle),
        message: l10n.newChatNotFoundBody,
      ),
      NewChatError(:final failure) => RelayBanner(
        message: relayFailureText(l10n, failure),
        kind: RelayBannerKind.error,
        actionLabel: l10n.actionRetry,
        onAction: () => ref.read(newChatProvider.notifier).retry(),
      ),
    };
  }
}
