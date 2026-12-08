import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/reset_password_controller.dart';

class ResetPasswordScreen extends ConsumerStatefulWidget {
  const ResetPasswordScreen({super.key});

  @override
  ConsumerState<ResetPasswordScreen> createState() =>
      _ResetPasswordScreenState();
}

enum _ResetError { empty, mismatch }

class _ResetPasswordScreenState extends ConsumerState<ResetPasswordScreen> {
  final _token = TextEditingController();
  final _password = TextEditingController();
  final _confirm = TextEditingController();
  _ResetError? _validation;

  @override
  void dispose() {
    _token.dispose();
    _password.dispose();
    _confirm.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final token = _token.text.trim();
    final password = _password.text;
    if (token.isEmpty || password.isEmpty) {
      setState(() => _validation = _ResetError.empty);
      return;
    }
    if (password != _confirm.text) {
      setState(() => _validation = _ResetError.mismatch);
      return;
    }
    setState(() => _validation = null);
    await ref
        .read(resetPasswordControllerProvider.notifier)
        .reset(token: token, newPassword: password);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(resetPasswordControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    final validation = _validation;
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
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayBanner(
            message: l10n.resetPasswordHint,
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldResetToken,
            controller: _token,
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldNewPassword,
            controller: _password,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            autofillHints: const [AutofillHints.newPassword],
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldConfirmNewPassword,
            controller: _confirm,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onSubmitted: (_) => _submit(),
          ),
          if (validation != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: switch (validation) {
                _ResetError.empty => l10n.validationResetEmpty,
                _ResetError.mismatch => l10n.validationPasswordMismatch,
              },
              kind: RelayBannerKind.error,
            ),
          ],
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
