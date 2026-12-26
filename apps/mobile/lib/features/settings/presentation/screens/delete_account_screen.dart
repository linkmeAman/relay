import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// Confirms account deletion with the current password.
class DeleteAccountScreen extends StatefulWidget {
  const DeleteAccountScreen({
    super.key,
    required this.onDelete,
    this.topBanner,
  });

  final Future<bool> Function(String password) onDelete;
  final Widget? topBanner;

  @override
  State<DeleteAccountScreen> createState() => _DeleteAccountScreenState();
}

class _DeleteAccountScreenState extends State<DeleteAccountScreen> {
  final _password = TextEditingController();
  bool _busy = false;
  bool _unknown = false;
  RelayFailure? _failure;

  @override
  void dispose() {
    _password.clear();
    _password.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_busy || _password.text.isEmpty) return;
    setState(() {
      _busy = true;
      _failure = null;
      _unknown = false;
    });
    try {
      final deleted = await widget.onDelete(_password.text);
      if (mounted && !deleted) setState(() => _unknown = true);
    } on RelayFailure catch (failure) {
      if (mounted) setState(() => _failure = failure);
    } on Object {
      if (mounted) {
        setState(() => _failure = const RelayFailure(RelayErrorCode.internal));
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final failure = _failure;
    final wrong = failure?.code == RelayErrorCode.invalidCredentials;
    final banner = _unknown
        ? l10n.deleteAccountUnknown
        : failure == null || wrong
        ? null
        : failure.code == RelayErrorCode.deletionUnavailable
        ? l10n.deleteAccountUnavailable
        : relayFailureText(l10n, failure);
    return PopScope(
      canPop: !_busy,
      child: RelayScaffold(
        title: l10n.deleteAccountTitle,
        topBanner: widget.topBanner,
        bottomBar: RelayButton(
          label: l10n.deleteAccountTitle,
          variant: RelayButtonVariant.destructive,
          loading: _busy,
          expand: true,
          onPressed: _busy || _password.text.isEmpty ? null : _submit,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (banner != null) ...[
              RelayBanner(message: banner, kind: RelayBannerKind.error),
              const SizedBox(height: RelaySpacing.lg),
            ],
            Text(l10n.deleteAccountExplanation),
            const SizedBox(height: RelaySpacing.lg),
            AutofillGroup(
              child: RelayTextField(
                label: l10n.fieldPassword,
                controller: _password,
                obscureText: true,
                showPasswordLabel: l10n.a11yShowPassword,
                hidePasswordLabel: l10n.a11yHidePassword,
                autofillHints: const [AutofillHints.password],
                textInputAction: TextInputAction.done,
                enabled: !_busy,
                error: wrong ? l10n.deleteAccountWrongPassword : null,
                onChanged: (_) => setState(() {
                  if (wrong) _failure = null;
                }),
                onSubmitted: (_) => _submit(),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
