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
import '../../application/register_controller.dart';

class RegisterScreen extends ConsumerStatefulWidget {
  const RegisterScreen({super.key});

  @override
  ConsumerState<RegisterScreen> createState() => _RegisterScreenState();
}

enum _RegisterError { empty, mismatch }

class _RegisterScreenState extends ConsumerState<RegisterScreen> {
  final _handle = TextEditingController();
  final _email = TextEditingController();
  final _password = TextEditingController();
  final _confirm = TextEditingController();
  _RegisterError? _validation;

  @override
  void dispose() {
    _handle.dispose();
    _email.dispose();
    _password.dispose();
    _confirm.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final handle = _handle.text.trim();
    final email = _email.text.trim();
    final password = _password.text;
    if (handle.isEmpty || email.isEmpty || password.isEmpty) {
      setState(() => _validation = _RegisterError.empty);
      return;
    }
    if (password != _confirm.text) {
      setState(() => _validation = _RegisterError.mismatch);
      return;
    }
    setState(() => _validation = null);
    final ok = await ref
        .read(registerControllerProvider.notifier)
        .register(handle: handle, email: email, password: password);
    if (!mounted || !ok) return;
    context.goNamed(
      AppRoutes.verifyEmailName,
      queryParameters: {'email': email},
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(registerControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    final validation = _validation;
    return RelayScaffold(
      title: l10n.createAccountTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayTextField(
            label: l10n.fieldHandle,
            controller: _handle,
            helper: l10n.validationHandleInvalid,
            autofillHints: const [AutofillHints.newUsername],
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldEmail,
            controller: _email,
            keyboardType: TextInputType.emailAddress,
            autofillHints: const [AutofillHints.email],
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldPassword,
            controller: _password,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            autofillHints: const [AutofillHints.newPassword],
            helper: l10n.validationPasswordLength,
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldConfirmPassword,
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
                _RegisterError.empty => l10n.validationRegisterEmpty,
                _RegisterError.mismatch => l10n.validationPasswordMismatch,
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
            label: l10n.actionCreateAccount,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionIAlreadyHaveAccount,
            variant: RelayButtonVariant.text,
            onPressed: busy ? null : () => context.goNamed(AppRoutes.loginName),
          ),
        ],
      ),
    );
  }
}
