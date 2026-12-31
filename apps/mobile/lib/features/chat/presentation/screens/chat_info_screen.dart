import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/contact_action_controller.dart';
import '../../application/conversation_controller.dart';
import '../../application/saved_messages_providers.dart';
import '../widgets/block_actions.dart';
import '../widgets/copy_username.dart';
import '../widgets/peer_name.dart';
import '../widgets/report_person.dart';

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
    final identity = peer.value;
    final start = ref.watch(chatStartProvider(conversationId));
    final contact = ref.watch(chatContactProvider(conversationId));
    final busy = ref.watch(contactActionProvider(conversationId));
    return RelayScaffold(
      title: l10n.chatInfoTitle,
      width: RelayContentWidth.list,
      topBanner: topBanner,
      scroll: identity != null,
      child: identity != null
          ? _Identity(
              onSaved: ref.watch(savedMessagesAvailableProvider)
                  ? () => pushOnce(
                      context,
                      AppRoutes.savedMessagesName,
                      queryParameters: {
                        AppRoutes.conversationIdParam: conversationId,
                      },
                    )
                  : null,
              handle: identity.handle,
              deleted: identity.deleted,
              start: start,
              contact: contact,
              busy: busy,
              onCopy: () => copyPeerUsername(context, ref, conversationId),
              onChangeBlocked: contact == null
                  ? null
                  : () => changeBlocked(context, ref, conversationId, contact),
              onReport: ref.watch(chatCanReportProvider(conversationId))
                  ? () => reportPerson(context, ref, conversationId)
                  : null,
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
  const _Identity({
    required this.onSaved,
    required this.handle,
    required this.deleted,
    required this.start,
    required this.contact,
    required this.busy,
    required this.onCopy,
    required this.onChangeBlocked,
    required this.onReport,
  });

  final VoidCallback? onSaved;
  final String handle;
  final bool deleted;
  final DateTime? start;
  final ChatContact? contact;
  final bool busy;
  final VoidCallback onCopy;
  final VoidCallback? onChangeBlocked;

  /// Null when the server doesn't let the caller report.
  final VoidCallback? onReport;

  @override
  Widget build(BuildContext context) {
    final contact = this.contact;
    final onReport = this.onReport;
    final canChange = contact != null && contact.canChange;
    return Padding(
      // With the scaffold's own `lg` this is `xl` above and below.
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.sm),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayHero(
            colors: RelaySemanticColors.of(context).areaChats,
            child: Column(
              children: [
                ExcludeSemantics(
                  child: RelayAvatar(
                    handle: deleted ? null : handle,
                    size: RelayAvatarSize.hero,
                  ),
                ),
                const SizedBox(height: RelaySpacing.lg),
                Semantics(
                  header: true,
                  child: Text(
                    shownName(
                      context,
                      peerName(
                        AppLocalizations.of(context),
                        handle,
                        deleted: deleted,
                      ),
                    ),
                    textAlign: TextAlign.center,
                    style: Theme.of(context).textTheme.titleLarge?.copyWith(
                      color: RelaySemanticColors.of(context).areaChats.on,
                    ),
                  ),
                ),
                if (start case final start?) ...[
                  const SizedBox(height: RelaySpacing.xs),
                  _StartedOn(start),
                ],
              ],
            ),
          ),
          const SizedBox(height: RelaySpacing.xl),
          if (deleted)
            Text(
              AppLocalizations.of(context).deletedCannotMessage,
              textAlign: TextAlign.center,
            )
          else
            RelaySection(
              children: [
                RelaySettingsRow(
                  title: AppLocalizations.of(context).actionCopyUsername,
                  icon: Icons.content_copy_rounded,
                  onTap: onCopy,
                ),
              ],
            ),
          if (onSaved != null) ...[
            const SizedBox(height: RelaySpacing.lg),
            RelaySection(
              children: [
                RelaySettingsRow(
                  title: AppLocalizations.of(context).savedMessagesTitle,
                  icon: Icons.bookmark_rounded,
                  chevron: true,
                  onTap: onSaved,
                ),
              ],
            ),
          ],
          if (canChange || onReport != null) ...[
            const SizedBox(height: RelaySpacing.lg),
            RelaySection(
              children: [
                if (canChange)
                  ContactBlockRow(
                    blockedByMe: contact.blockedByMe,
                    busy: busy,
                    onTap: onChangeBlocked,
                  ),
                if (onReport != null) ReportPersonRow(onTap: onReport),
              ],
            ),
            const SizedBox(height: RelaySpacing.xl),
          ],
        ],
      ),
    );
  }
}

/// The day the chat started, on the calendar of the phone. Nobody reports that
/// the phone's time zone changed, so it is worked out again whenever the app
/// comes to the front.
class _StartedOn extends StatefulWidget {
  const _StartedOn(this.start);

  final DateTime start;

  @override
  State<_StartedOn> createState() => _StartedOnState();
}

class _StartedOnState extends State<_StartedOn> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onResume: () => setState(() {}));
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final date = relayFullDateLabel(
      widget.start,
      locale: Localizations.localeOf(context),
    );
    return Text(
      AppLocalizations.of(context).chatStartedOn(date),
      textAlign: TextAlign.center,
      style: theme.textTheme.bodyMedium?.copyWith(
        color: RelaySemanticColors.of(context).areaChats.on,
      ),
    );
  }
}
