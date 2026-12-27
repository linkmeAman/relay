import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/feedback/copy_username.dart';
import '../../application/conversation_controller.dart';

/// Copies the username of the person in one chat, as the signed-in account
/// holds it at this moment. What a page or sheet was opened with may belong to
/// an account that has gone since. Says that it failed when there is no name.
Future<void> copyPeerUsername(
  BuildContext context,
  WidgetRef ref,
  String conversationId,
) async {
  final peer = ref.read(chatPeerProvider(conversationId)).value;
  if (peer?.deleted ?? false) return;
  if (peer != null) return copyUsername(context, peer.handle);
  RelaySnackbar.show(
    context,
    message: AppLocalizations.of(context).usernameCopyFailed,
  );
}
