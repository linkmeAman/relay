import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/conversation_controller.dart';
import '../widgets/copy_username.dart';

/// Who a chat is with (`design/14` §3.6). It shows only what this phone holds
/// and asks the server for nothing.
class ChatInfoScreen extends ConsumerWidget {
  const ChatInfoScreen({
    super.key,
    required this.conversationId,
    this.topBanner,
  });

  final String conversationId;

  /// Sits under the app bar: the "credentials not saved" warning.
  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final peer = ref.watch(chatPeerProvider(conversationId));
    final handle = peer.value;
    return RelayScaffold(
      title: l10n.chatInfoTitle,
      width: RelayContentWidth.list,
      topBanner: topBanner,
      scroll: handle != null,
      child: handle != null
          ? _Identity(
              handle: handle,
              onCopy: () => copyPeerUsername(context, ref, conversationId),
            )
          : Center(
              child: SingleChildScrollView(
                child: switch (peer) {
                  AsyncLoading() => RelayLoadingView(
                    label: l10n.chatInfoLoading,
                  ),
                  AsyncError(:final error) => RelayErrorView(
                    message: l10n.chatInfoLoadFailed,
                    onRetry: relayFailureRetryable(error)
                        ? () => ref.invalidate(
                            conversationSummaryProvider(conversationId),
                          )
                        : null,
                  ),
                  AsyncData() => RelayEmptyView(
                    illustration: RelayIllustrationKind.noResult,
                    title: l10n.chatInfoUnknownTitle,
                    message: l10n.chatInfoUnknownBody,
                  ),
                },
              ),
            ),
    );
  }
}

class _Identity extends StatelessWidget {
  const _Identity({required this.handle, required this.onCopy});

  final String handle;
  final VoidCallback onCopy;

  @override
  Widget build(BuildContext context) {
    return Padding(
      // With the scaffold's own `lg` this is `xl` above and below.
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.sm),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Center(
            // The name below says the same.
            child: ExcludeSemantics(
              child: RelayAvatar(handle: handle, size: RelayAvatarSize.hero),
            ),
          ),
          const SizedBox(height: RelaySpacing.lg),
          Semantics(
            header: true,
            child: Text(
              '@$handle',
              // The `@` stays in front in right-to-left languages.
              textDirection: TextDirection.ltr,
              textAlign: TextAlign.center,
              style: Theme.of(context).textTheme.titleLarge,
            ),
          ),
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [
              RelaySettingsRow(
                title: AppLocalizations.of(context).actionCopyUsername,
                icon: Icons.content_copy_rounded,
                onTap: onCopy,
              ),
            ],
          ),
        ],
      ),
    );
  }
}
