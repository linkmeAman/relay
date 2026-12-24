import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/forgot_password_controller.dart';
import '../widgets/auth_failure_banner.dart';

/// Forgot password (`design/13` §7): the account's email, then "Send code",
/// which always continues to Reset password (the server answers 202 whether
/// or not the account exists). Only `network` and `internal` show errors.
class ForgotPasswordScreen extends ConsumerStatefulWidget {
  const ForgotPasswordScreen({super.key, this.releaseMode = kReleaseMode});

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  @override
  ConsumerState<ForgotPasswordScreen> createState() =>
      _ForgotPasswordScreenState();
}

class _ForgotPasswordScreenState extends ConsumerState<ForgotPasswordScreen> {
  final _email = TextEditingController();
  bool _showError = false;

  @override
  void dispose() {
    _email.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final email = _email.text.trim();
    if (!AuthFieldRules.isEmail(email)) {
      setState(() => _showError = true);
      return;
    }
    final ok = await ref
        .read(forgotPasswordControllerProvider.notifier)
        .request(email);
    if (!mounted || !ok) return;
    context.pushReplacementNamed(
      AppRoutes.resetPasswordName,
      queryParameters: {AppRoutes.emailParam: email},
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(forgotPasswordControllerProvider);
    final failure = submit.failure;
    final error = _showError && !AuthFieldRules.isEmail(_email.text.trim())
        ? l10n.validationEmailInvalid
        : null;
    return RelayScaffold(
      bottomBar: RelayButton(
        label: l10n.actionSendCode,
        size: RelayButtonSize.large,
        expand: true,
        loading: submit.busy,
        onPressed: _submit,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Center(
            child: RelayIllustration(
              kind: RelayIllustrationKind.inbox,
              size: RelaySize.illustrationCompact,
            ),
          ),
          RelayStepHeader(title: l10n.forgotTitle, body: l10n.forgotBody),
          const SizedBox(height: RelaySpacing.xl),
          if (failure != null) ...[
            AuthFailureBanner(
              failure: failure,
              errorContext: RelayErrorContext.forgotPassword,
              releaseMode: widget.releaseMode,
            ),
            const SizedBox(height: RelaySpacing.lg),
          ],
          AutofillGroup(
            child: RelayTextField(
              label: l10n.fieldEmail,
              controller: _email,
              exactText: true,
              error: error,
              autofocus: true,
              enabled: !submit.busy,
              keyboardType: TextInputType.emailAddress,
              autofillHints: const [AutofillHints.email],
              textInputAction: TextInputAction.done,
              onChanged: (_) {
                if (_showError) setState(() {});
              },
              onSubmitted: (_) => _submit(),
            ),
          ),
        ],
      ),
    );
  }
}
