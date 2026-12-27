import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_feature_icon.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_providers.dart';
import '../../application/server_url_validator.dart';
import '../../application/session_controller.dart';

/// Opens the Server sheet (`design/13` §3) and, after a save, shows "Server
/// saved.". Resolves to true when a server was saved. [releaseMode] decides
/// whether `http` is refused; tests inject it.
Future<bool> showServerSheet(
  BuildContext context, {
  bool releaseMode = kReleaseMode,
}) async {
  final l10n = AppLocalizations.of(context);
  final saved = await RelaySheet.show<bool>(
    context,
    title: l10n.serverSheetTitle,
    child: ServerSheetForm(releaseMode: releaseMode),
  );
  if (saved != true) return false;
  if (context.mounted) RelaySnackbar.show(context, message: l10n.serverSaved);
  return true;
}

/// The Server sheet's body: the address, validated on Save, then saved
/// through `SessionController.saveServerUrl`, which restarts the engine.
/// Offered only while no session is stored (Welcome and Sign in).
class ServerSheetForm extends ConsumerStatefulWidget {
  const ServerSheetForm({super.key, this.releaseMode = kReleaseMode});

  final bool releaseMode;

  @override
  ConsumerState<ServerSheetForm> createState() => _ServerSheetFormState();
}

class _ServerSheetFormState extends ConsumerState<ServerSheetForm> {
  final _address = TextEditingController();
  String? _error;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _prefill();
  }

  Future<void> _prefill() async {
    String url;
    try {
      url = await ref.read(savedServerUrlProvider.future);
    } on Object {
      // Leave the field empty rather than escaping as an uncaught error.
      return;
    }
    if (!mounted || _address.text.isNotEmpty) return;
    _address.text = url;
  }

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    if (_busy) return;
    final l10n = AppLocalizations.of(context);
    final check = validateServerUrl(
      _address.text,
      releaseMode: widget.releaseMode,
    );
    final url = check.url;
    if (url == null) {
      setState(
        () => _error = switch (check.error) {
          ServerUrlError.httpsRequired => l10n.validationServerHttps,
          _ => l10n.validationServerFormat,
        },
      );
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    String? error;
    try {
      final result = await ref
          .read(sessionControllerProvider.notifier)
          .saveServerUrl(url);
      if (result == ServerSaveResult.sessionStored) {
        error = l10n.serverSessionStored;
      }
    } on RelayFailure catch (failure) {
      error = relayFailureText(l10n, failure, serverAddress: url);
    } on Object {
      error = l10n.errorGeneric;
    }
    if (!mounted) return;
    if (error != null) {
      setState(() {
        _busy = false;
        _error = error;
      });
      return;
    }
    ref.invalidate(savedServerUrlProvider);
    Navigator.of(context).pop(true);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    // While a save is pending the sheet cannot be dismissed: the write
    // must not finish behind a closed sheet with stale provider state.
    return PopScope(
      canPop: !_busy,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          RelayFeatureIcon(
            icon: Icons.dns_rounded,
            colors: RelaySemanticColors.of(context).iconTile,
          ),
          const SizedBox(height: RelaySpacing.lg),
          Text(
            l10n.serverSheetBody,
            style: theme.textTheme.bodyLarge?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          const SizedBox(height: RelaySpacing.lg),
          RelayTextField(
            label: l10n.fieldServerAddress,
            hint: l10n.serverSheetHint,
            exactText: true,
            controller: _address,
            error: _error,
            keyboardType: TextInputType.url,
            textInputAction: TextInputAction.done,
            autofillHints: const [AutofillHints.url],
            enabled: !_busy,
            onChanged: _error == null
                ? null
                : (_) => setState(() => _error = null),
            onSubmitted: (_) => _save(),
          ),
          const SizedBox(height: RelaySpacing.xl),
          RelayButton(
            label: l10n.actionSave,
            loading: _busy,
            expand: true,
            onPressed: _save,
          ),
        ],
      ),
    );
  }
}
