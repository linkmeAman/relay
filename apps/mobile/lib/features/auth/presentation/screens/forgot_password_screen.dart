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
import '../../application/forgot_password_controller.dart';

class ForgotPasswordScreen extends ConsumerStatefulWidget {
  const ForgotPasswordScreen({super.key});

  @override
  ConsumerState<ForgotPasswordScreen> createState() =>
      _ForgotPasswordScreenState();
}

class _ForgotPasswordScreenState extends ConsumerState<ForgotPasswordScreen> {
  final _email = TextEditingController();
  String? _validation;

  @override
  void dispose() {
    _email.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final email = _email.text.trim();
    if (email.isEmpty) {
      setState(() => _validation = 'Enter your email address.');
      return;
    }
    setState(() => _validation = null);
    await ref.read(forgotPasswordControllerProvider.notifier).request(email);
  }

  @override
  Widget build(BuildContext context) {
    final submit = ref.watch(forgotPasswordControllerProvider);
    if (submit.success) {
      return RelayScaffold(
        title: 'Forgot password',
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const RelayBanner(
              message:
                  'If that email has an account, a reset email is on its way.',
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.lg),
            RelayButton(
              label: 'Enter reset token',
              onPressed: () => context.goNamed(AppRoutes.resetPasswordName),
            ),
            const SizedBox(height: RelaySpacing.sm),
            TextButton(
              onPressed: () => context.goNamed(AppRoutes.loginName),
              child: const Text('Back to sign in'),
            ),
          ],
        ),
      );
    }
    return RelayScaffold(
      title: 'Forgot password',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const RelayBanner(
            message:
                'We will email a reset token to the address on your account.',
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Email',
            controller: _email,
            keyboardType: TextInputType.emailAddress,
            autofillHints: const [AutofillHints.email],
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
            label: 'Send reset email',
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
