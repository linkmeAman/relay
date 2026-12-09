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
import '../../application/forgot_password_controller.dart';
import '../widgets/auth_navigation.dart';

class ForgotPasswordScreen extends ConsumerStatefulWidget {
  const ForgotPasswordScreen({super.key});

  @override
  ConsumerState<ForgotPasswordScreen> createState() =>
      _ForgotPasswordScreenState();
}

class _ForgotPasswordScreenState extends ConsumerState<ForgotPasswordScreen> {
  final _email = TextEditingController();
  bool _submitted = false;
  RelayFieldError? _emailError;

  @override
  void dispose() {
    _email.dispose();
    super.dispose();
  }

  void _validate() {
    setState(() {
      _emailError = RelayValidators.email(_email.text.trim());
    });
  }

  Future<void> _submit() async {
    setState(() => _submitted = true);
    _validate();
    if (_emailError != null) return;
    await ref
        .read(forgotPasswordControllerProvider.notifier)
        .request(_email.text.trim());
  }

  String? _errorText(RelayFieldError? error, AppLocalizations l10n) {
    if (error == null) return null;
    return switch (error) {
      RelayFieldError.required => l10n.validationEmailEmpty,
      RelayFieldError.emailFormat => l10n.validationEmailInvalid,
      RelayFieldError.handleFormat => l10n.validationHandleInvalid,
      RelayFieldError.passwordLength => l10n.validationPasswordLength,
      RelayFieldError.mismatch => l10n.validationPasswordMismatch,
    };
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(forgotPasswordControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    if (submit.success) {
      return RelayScaffold(
        title: l10n.forgotPasswordTitle,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            RelayBanner(
              message: l10n.forgotPasswordSent,
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.lg),
            RelayButton(
              label: l10n.actionEnterResetToken,
              onPressed: () => context.pushReplacementNamed(
                AppRoutes.resetPasswordName,
                queryParameters: {AppRoutes.emailParam: _email.text.trim()},
              ),
            ),
            const SizedBox(height: RelaySpacing.sm),
            RelayButton(
              label: l10n.actionBackToSignIn,
              variant: RelayButtonVariant.text,
              onPressed: () => backToSignIn(context),
            ),
          ],
        ),
      );
    }
    return RelayScaffold(
      title: l10n.forgotPasswordTitle,
      showAppBar: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayHeader(appName: l10n.appTitle, title: l10n.forgotPasswordTitle),
          const SizedBox(height: RelaySpacing.xl),
          RelayBanner(
            message: l10n.forgotPasswordHint,
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldEmail,
            controller: _email,
            keyboardType: TextInputType.emailAddress,
            error: _submitted ? _errorText(_emailError, l10n) : null,
            autofillHints: const [AutofillHints.email],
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
            label: l10n.actionSendResetEmail,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionBackToSignIn,
            variant: RelayButtonVariant.text,
            onPressed: busy ? null : () => backToSignIn(context),
          ),
        ],
      ),
    );
  }
}
