import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../application/contact_action_controller.dart';
import '../../application/conversation_controller.dart';

/// Blocks the person in a chat after a confirmation, or unblocks them at once
/// (ADR-063). An error shows even when the page that asked has closed since:
/// nobody should believe that a block worked.
Future<void> changeBlocked(
  BuildContext context,
  WidgetRef ref,
  String conversationId,
  ChatContact contact,
) async {
  final l10n = AppLocalizations.of(context);
  final app = Navigator.of(context, rootNavigator: true).context;
  final container = ProviderScope.containerOf(context, listen: false);
  final block = !contact.blockedByMe;
  if (ref.read(chatPeerProvider(conversationId)).value?.deleted ?? false) {
    return;
  }
  if (block) {
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.blockConfirmTitle(contact.handle),
      body: l10n.blockConfirmBody(contact.handle),
      confirmLabel: l10n.actionBlock,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!confirmed ||
        !context.mounted ||
        (ref.read(chatPeerProvider(conversationId)).value?.deleted ?? false)) {
      return;
    }
  }
  final failure = await ref
      .read(contactActionProvider(conversationId).notifier)
      .setBlocked(userId: contact.userId, blocked: block);
  if (failure == null ||
      !app.mounted ||
      (container.read(chatPeerProvider(conversationId)).value?.deleted ??
          false)) {
    return;
  }
  RelayHaptics.error();
  RelaySnackbar.show(
    app,
    message: switch (failure) {
      ContactChangeRefused(:final failure) => contactFailureText(
        l10n,
        failure,
        handle: contact.handle,
        block: block,
      ),
      ContactChangeUnconfirmed() => l10n.contactChangeUnconfirmed,
    },
  );
}

/// Why [handle] could not be blocked or unblocked (UID-041). Causes a person
/// can act on keep their own text; the general texts speak of other things,
/// like a username nobody has.
String contactFailureText(
  AppLocalizations l10n,
  RelayFailure failure, {
  required String handle,
  required bool block,
}) => switch (failure.code) {
  RelayErrorCode.rateLimited ||
  RelayErrorCode.unauthorized ||
  RelayErrorCode.tokenReused ||
  RelayErrorCode.notSignedIn ||
  RelayErrorCode.network ||
  RelayErrorCode.storage => relayFailureText(l10n, failure),
  _ => block ? l10n.blockFailed(handle) : l10n.unblockFailed(handle),
};

/// The Block or Unblock row shared by Chat info and the three-dot chat menu.
/// While [busy] it can't be tapped and says so, also to a screen reader
/// (UID-009, UID-013).
class ContactBlockRow extends StatelessWidget {
  const ContactBlockRow({
    super.key,
    required this.blockedByMe,
    required this.busy,
    required this.onTap,
  });

  final bool blockedByMe;
  final bool busy;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final label = blockedByMe ? l10n.actionUnblock : l10n.actionBlock;
    return Semantics(
      container: busy,
      button: busy ? true : null,
      enabled: busy ? false : null,
      label: busy ? label : null,
      value: busy ? l10n.a11yInProgress : null,
      liveRegion: busy ? true : null,
      excludeSemantics: busy,
      child: RelaySettingsRow(
        title: label,
        icon: blockedByMe ? Icons.lock_open_rounded : Icons.block_rounded,
        destructive: !blockedByMe,
        onTap: busy ? null : onTap,
        trailing: busy
            ? const SizedBox.square(
                dimension: RelaySize.spinner,
                child: CircularProgressIndicator(strokeWidth: 2),
              )
            : null,
      ),
    );
  }
}
