import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_snackbar.dart';

/// Copies [handle] the way New chat accepts it, without the `@`, and says how
/// it went once the phone has answered. After [context] is gone it says
/// nothing.
Future<void> copyUsername(BuildContext context, String handle) async {
  var copied = true;
  try {
    await Clipboard.setData(ClipboardData(text: handle));
  } on PlatformException {
    copied = false;
  }
  if (!context.mounted) return;
  final l10n = AppLocalizations.of(context);
  RelaySnackbar.show(
    context,
    message: copied ? l10n.usernameCopied : l10n.usernameCopyFailed,
  );
}
