import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_text_field.dart';

/// The server-address field shared by sign-in and sign-up (UID-005).
///
/// Both screens save the address typed here and then talk to it, so a new user
/// on a second phone reaches the server instead of that phone's loopback.
class AuthServerAddressField extends StatelessWidget {
  const AuthServerAddressField({
    super.key,
    required this.controller,
    required this.enabled,
    required this.onSubmitted,
  });

  final TextEditingController controller;
  final bool enabled;
  final VoidCallback onSubmitted;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayTextField(
      label: l10n.fieldServerAddress,
      controller: controller,
      helper: l10n.fieldServerAddressHint,
      keyboardType: TextInputType.url,
      textInputAction: TextInputAction.done,
      enabled: enabled,
      onSubmitted: (_) => onSubmitted(),
    );
  }
}
