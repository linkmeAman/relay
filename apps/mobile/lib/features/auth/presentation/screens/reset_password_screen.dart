import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_banner.dart';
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

class _ResetPasswordScreenState extends ConsumerState<ResetPasswordScreen> {
  final _token = TextEditingController();
  final _password = TextEditingController();
  final _confirm = TextEditingController();
  String? _validation;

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
      setState(() => _validation = 'Enter the token and a new password.');
      return;
    }
    if (password != _confirm.text) {
      setState(() => _validation = 'The two passwords do not match.');
      return;
    }
    setState(() => _validation = null);
    await ref
        .read(resetPasswordControllerProvider.notifier)
        .reset(token: token, newPassword: password);
  }

  @override
  Widget build(BuildContext context) {
    final submit = ref.watch(resetPasswordControllerProvider);
    if (submit.success) {
      return RelayScaffold(
        title: 'Reset password',
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const RelayBanner(
              message: 'Password changed. Sign in with the new password.',
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.lg),
            RelayButton(
              label: 'Back to sign in',
              onPressed: () => context.goNamed(AppRoutes.loginName),
            ),
          ],
        ),
      );
    }
    return RelayScaffold(
      title: 'Reset password',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const RelayBanner(
            message: 'Copy the reset token from the email and choose a new password.',
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Reset token',
            controller: _token,
            textInputAction: TextInputAction.next,
            enabled: !submit.busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'New password',
            controller: _password,
            obscureText: true,
            autofillHints: const [AutofillHints.newPassword],
            textInputAction: TextInputAction.next,
            enabled: !submit.busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Confirm new password',
            controller: _confirm,
            obscureText: true,
            textInputAction: TextInputAction.done,
            enabled: !submit.busy,
            onSubmitted: (_) => _submit(),
          ),
          if (_validation != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(message: _validation!, kind: RelayBannerKind.error),
          ],
          if (submit.failure != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: relayFailureText(submit.failure!),
              kind: RelayBannerKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: 'Set new password',
            loading: submit.busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          TextButton(
            onPressed: submit.busy
                ? null
                : () => context.goNamed(AppRoutes.loginName),
            child: const Text('Back to sign in'),
          ),
        ],
      ),
    );
  }
}
