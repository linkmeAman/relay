import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';
import '../../application/contact_action_controller.dart';
import '../../application/conversation_controller.dart';
import 'block_actions.dart';
import 'composer.dart';

/// The bottom of a chat: the message box, or "You blocked @name" with Unblock
/// (ADR-063). The box goes only when it has nothing left to save or to wait
/// for; until then it stays with its text and its own notice (ADR-061).
class ComposerArea extends ConsumerStatefulWidget {
  const ComposerArea({super.key, required this.conversationId, this.onSent});

  final String conversationId;
  final VoidCallback? onSent;

  @override
  ConsumerState<ComposerArea> createState() => _ComposerAreaState();
}

class _ComposerAreaState extends ConsumerState<ComposerArea> {
  @override
  void initState() {
    super.initState();
    // Also at once, for a text that an earlier visit could not save.
    ref.listenManual(
      conversationSummaryProvider(widget.conversationId).select(
        (summary) =>
            (summary.value?.peerDeleted ?? false) ||
            (summary.value?.contactState?.blockedByMe ?? false),
      ),
      (_, blocked) {
        if (!blocked) return;
        ref.read(composerProvider(widget.conversationId).notifier).saveNow();
      },
      fireImmediately: true,
    );
  }

  @override
  Widget build(BuildContext context) {
    final contact = ref.watch(chatContactProvider(widget.conversationId));
    final deleted =
        ref.watch(chatPeerProvider(widget.conversationId)).value?.deleted ??
        false;
    final busy = ref.watch(contactActionProvider(widget.conversationId));
    // Watched behind the row too, so the box comes back with the same text.
    ref.watch(composerProvider(widget.conversationId).notifier);
    if ((deleted || (contact?.blockedByMe ?? false)) &&
        ref.watch(composerSettledProvider(widget.conversationId))) {
      return _BlockedBar(
        label: deleted
            ? AppLocalizations.of(context).deletedCannotMessage
            : AppLocalizations.of(context).chatBlockedBanner(contact!.handle),
        busy: busy,
        onUnblock: deleted
            ? null
            : () =>
                  changeBlocked(context, ref, widget.conversationId, contact!),
      );
    }
    return Composer(
      conversationId: widget.conversationId,
      onSent: widget.onSent,
      peerDeleted: deleted,
      blockedHandle: contact != null && contact.blockedByMe
          ? contact.handle
          : null,
      above: busy && !deleted
          ? RelayLoadingView(
              label: AppLocalizations.of(context).contactChangePending,
              compact: true,
            )
          : null,
    );
  }
}

class _BlockedBar extends StatelessWidget {
  const _BlockedBar({
    required this.label,
    required this.busy,
    required this.onUnblock,
  });

  final String label;
  final bool busy;
  final VoidCallback? onUnblock;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final label = Semantics(
      container: true,
      liveRegion: true,
      child: Row(
        children: [
          Icon(
            Icons.block_rounded,
            size: RelaySize.iconDense,
            color: scheme.onSurfaceVariant,
          ),
          const SizedBox(width: RelaySpacing.sm),
          Expanded(
            child: Text(
              this.label,
              style: theme.textTheme.bodyMedium?.copyWith(
                color: scheme.onSurfaceVariant,
              ),
            ),
          ),
        ],
      ),
    );
    final button = onUnblock == null
        ? null
        : RelayButton(
            label: l10n.actionUnblock,
            variant: RelayButtonVariant.tonal,
            loading: busy,
            onPressed: onUnblock,
          );
    final stacked = MediaQuery.textScalerOf(context).scale(1) > 1.5;
    return ColoredBox(
      color: scheme.surfaceContainer,
      child: SafeArea(
        top: false,
        // Moves only when the chat has less room than the row needs.
        child: SingleChildScrollView(
          primary: false,
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.lg,
              vertical: RelaySpacing.sm,
            ),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: RelayLayout.listWidth,
                ),
                child: button == null
                    ? label
                    : stacked
                    ? Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          label,
                          const SizedBox(height: RelaySpacing.sm),
                          Align(
                            alignment: AlignmentDirectional.centerEnd,
                            child: button,
                          ),
                        ],
                      )
                    : Row(
                        children: [
                          Expanded(child: label),
                          const SizedBox(width: RelaySpacing.md),
                          button,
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
