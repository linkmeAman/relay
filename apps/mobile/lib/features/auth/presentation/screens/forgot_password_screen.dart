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
import '../../application/forgot_password_controller.dart';

class ForgotPasswordScreen extends ConsumerStatefulWidget {
  const ForgotPasswordScreen({super.key});

  @override
  ConsumerState<ForgotPasswordScreen> createState() =>
      _ForgotPasswordScreenState();
}

enum _ForgotError { emailEmpty }

class _ForgotPasswordScreenState extends ConsumerState<ForgotPasswordScreen> {
  final _email = TextEditingController();
  _ForgotError? _validation;

  @override
  void dispose() {
    _email.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final email = _email.text.trim();
    if (email.isEmpty) {
      setState(() => _validation = _ForgotError.emailEmpty);
      return;
    }
    setState(() => _validation = null);
    await ref.read(forgotPasswordControllerProvider.notifier).request(email);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(forgotPasswordControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    final validation = _validation;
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
              onPressed: () => context.goNamed(AppRoutes.resetPasswordName),
            ),
            const SizedBox(height: RelaySpacing.sm),
            RelayButton(
              label: l10n.actionBackToSignIn,
              variant: RelayButtonVariant.text,
              onPressed: () => context.goNamed(AppRoutes.loginName),
            ),
          ],
        ),
      );
    }
    return RelayScaffold(
      title: l10n.forgotPasswordTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayBanner(
            message: l10n.forgotPasswordHint,
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldEmail,
            controller: _email,
            keyboardType: TextInputType.emailAddress,
            autofillHints: const [AutofillHints.email],
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onSubmitted: (_) => _submit(),
          ),
          if (validation != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: l10n.validationEmailEmpty,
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
            label: l10n.actionSendResetEmail,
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
