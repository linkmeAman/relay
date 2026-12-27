import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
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
  final _banner = GlobalKey();
  final _field = GlobalKey();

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
      if (mounted) {
        setState(() => _busy = false);
        _showFailure();
      }
    }
  }

  /// The warning is long: on a small phone what went wrong could be out of view.
  /// A wrong password is said under the field, everything else in the banner.
  void _showFailure() => WidgetsBinding.instance.addPostFrameCallback(
    (_) => (_banner.currentContext ?? _field.currentContext)
        ?.findRenderObject()
        ?.showOnScreen(),
  );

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
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _Warning(l10n.deleteAccountExplanation),
            const SizedBox(height: RelaySpacing.xl),
            if (banner != null) ...[
              RelayBanner(
                key: _banner,
                message: banner,
                kind: RelayBannerKind.error,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            AutofillGroup(
              child: RelayTextField(
                key: _field,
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
            const SizedBox(height: RelaySpacing.xl),
            // Under the field and not pinned: a pinned button on a small phone
            // asked for a password whose field was out of view.
            RelayButton(
              label: l10n.deleteAccountTitle,
              icon: Icons.delete_forever_rounded,
              variant: RelayButtonVariant.destructive,
              size: RelayButtonSize.large,
              loading: _busy,
              expand: true,
              explanation: _password.text.isEmpty
                  ? l10n.deleteAccountNeedsPassword
                  : null,
              onPressed: _busy || _password.text.isEmpty ? null : _submit,
            ),
          ],
        ),
      ),
    );
  }
}

/// What deleting does, on the colours of an error.
class _Warning extends StatelessWidget {
  const _Warning(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final color = theme.colorScheme.onErrorContainer;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: theme.colorScheme.errorContainer,
        borderRadius: BorderRadius.circular(RelayRadius.lg),
      ),
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Icon(Icons.warning_amber_rounded, color: color),
            const SizedBox(height: RelaySpacing.sm),
            Text(
              text,
              style: theme.textTheme.bodyMedium?.copyWith(color: color),
            ),
          ],
        ),
      ),
    );
  }
}
