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
import '../../application/verify_email_controller.dart';

class VerifyEmailScreen extends ConsumerStatefulWidget {
  const VerifyEmailScreen({super.key});

  @override
  ConsumerState<VerifyEmailScreen> createState() => _VerifyEmailScreenState();
}

class _VerifyEmailScreenState extends ConsumerState<VerifyEmailScreen> {
  final _token = TextEditingController();
  String? _validation;

  @override
  void dispose() {
    _token.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final token = _token.text.trim();
    if (token.isEmpty) {
      setState(() => _validation = 'Paste the token from the email.');
      return;
    }
    setState(() => _validation = null);
    await ref.read(verifyEmailControllerProvider.notifier).verify(token);
  }

  @override
  Widget build(BuildContext context) {
    final submit = ref.watch(verifyEmailControllerProvider);
    if (submit.success) {
      return RelayScaffold(
        title: 'Verify email',
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const RelayBanner(
              message: 'Email verified. You can sign in now.',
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
      title: 'Verify email',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const RelayBanner(
            message:
                'Copy the token from the verification email and paste it here.',
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Verification token',
            controller: _token,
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
            label: 'Verify',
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
