import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_header.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/validation/relay_validators.dart';
import '../../application/email_token.dart';
import '../../application/reset_password_controller.dart';

class ResetPasswordScreen extends ConsumerStatefulWidget {
  const ResetPasswordScreen({super.key});

  @override
  ConsumerState<ResetPasswordScreen> createState() =>
      _ResetPasswordScreenState();
}

class _ResetPasswordScreenState extends ConsumerState<ResetPasswordScreen> {
  final _token = TextEditingController();
  final _password = TextEditingController();
  final _confirm = TextEditingController();
  final _passwordFocus = FocusNode();
  final _confirmFocus = FocusNode();

  bool _submitted = false;
  RelayFieldError? _tokenError;
  RelayFieldError? _passwordError;
  RelayFieldError? _confirmError;

  @override
  void dispose() {
    _token.dispose();
    _password.dispose();
    _confirm.dispose();
    _passwordFocus.dispose();
    _confirmFocus.dispose();
    super.dispose();
  }

  void _validate() {
    setState(() {
      _tokenError = extractEmailToken(_token.text).isEmpty
          ? RelayFieldError.required
          : null;
      _passwordError = RelayValidators.password(_password.text);
      _confirmError = RelayValidators.confirmation(
        _confirm.text,
        _password.text,
      );
    });
  }

  Future<void> _submit() async {
    setState(() => _submitted = true);
    _validate();
    if (_tokenError != null ||
        _passwordError != null ||
        _confirmError != null) {
      return;
    }
    await ref
        .read(resetPasswordControllerProvider.notifier)
        .reset(
          token: extractEmailToken(_token.text),
          newPassword: _password.text,
        );
  }

  String? _errorText(RelayFieldError? error, AppLocalizations l10n) {
    if (error == null) return null;
    return switch (error) {
      RelayFieldError.required => l10n.validationRequired,
      RelayFieldError.handleFormat => l10n.validationHandleInvalid,
      RelayFieldError.emailFormat => l10n.validationEmailInvalid,
      RelayFieldError.passwordLength => l10n.validationPasswordLength,
      RelayFieldError.mismatch => l10n.validationPasswordMismatch,
    };
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(resetPasswordControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    if (submit.success) {
      return RelayScaffold(
        title: l10n.resetPasswordTitle,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            RelayBanner(
              message: l10n.resetPasswordDone,
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.lg),
            RelayButton(
              label: l10n.actionBackToSignIn,
              onPressed: () => context.goNamed(AppRoutes.loginName),
            ),
          ],
        ),
      );
    }
    return RelayScaffold(
      title: l10n.resetPasswordTitle,
      showAppBar: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayHeader(appName: l10n.appTitle, title: l10n.resetPasswordTitle),
          const SizedBox(height: RelaySpacing.xl),
          RelayBanner(
            message: l10n.resetPasswordHint,
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldResetToken,
            controller: _token,
            error: _submitted ? _errorText(_tokenError, l10n) : null,
            textInputAction: TextInputAction.next,
            enabled: !busy,
            onSubmitted: (_) => _passwordFocus.requestFocus(),
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldNewPassword,
            controller: _password,
            focusNode: _passwordFocus,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            helper: l10n.validationPasswordLength,
            error: _submitted ? _errorText(_passwordError, l10n) : null,
            autofillHints: const [AutofillHints.newPassword],
            textInputAction: TextInputAction.next,
            enabled: !busy,
            onChanged: _submitted ? (_) => _validate() : null,
            onSubmitted: (_) => _confirmFocus.requestFocus(),
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldConfirmNewPassword,
            controller: _confirm,
            focusNode: _confirmFocus,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            error: _submitted ? _errorText(_confirmError, l10n) : null,
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onChanged: _submitted ? (_) => _validate() : null,
            onSubmitted: (_) => _submit(),
          ),
          if (failure != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: relayFailureText(l10n, failure),
              kind: RelayBannerKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionSetNewPassword,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionBackToSignIn,
            variant: RelayButtonVariant.text,
            onPressed: busy ? null : () => context.goNamed(AppRoutes.loginName),
          ),
        ],
      ),
    );
  }
}
