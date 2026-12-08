import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_message.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../application/register_controller.dart';

class RegisterScreen extends ConsumerStatefulWidget {
  const RegisterScreen({super.key});

  @override
  ConsumerState<RegisterScreen> createState() => _RegisterScreenState();
}

class _RegisterScreenState extends ConsumerState<RegisterScreen> {
  final _handle = TextEditingController();
  final _email = TextEditingController();
  final _password = TextEditingController();
  final _confirm = TextEditingController();
  String? _validation;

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
      setState(() => _validation = 'Fill in handle, email and password.');
      return;
    }
    if (password != _confirm.text) {
      setState(() => _validation = 'The two passwords do not match.');
      return;
    }
    setState(() => _validation = null);
    final ok = await ref.read(registerControllerProvider.notifier).register(
          handle: handle,
          email: email,
          password: password,
        );
    if (!mounted || !ok) return;
    context.go(AppRoutes.verifyEmail);
  }

  @override
  Widget build(BuildContext context) {
    final submit = ref.watch(registerControllerProvider);
    return RelayScaffold(
      title: 'Create account',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayTextField(
            label: 'Handle',
            controller: _handle,
            autofillHints: const [AutofillHints.newUsername],
            textInputAction: TextInputAction.next,
            enabled: !submit.busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Email',
            controller: _email,
            keyboardType: TextInputType.emailAddress,
            autofillHints: const [AutofillHints.email],
            textInputAction: TextInputAction.next,
            enabled: !submit.busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Password',
            controller: _password,
            obscureText: true,
            autofillHints: const [AutofillHints.newPassword],
            textInputAction: TextInputAction.next,
            enabled: !submit.busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Confirm password',
            controller: _confirm,
            obscureText: true,
            textInputAction: TextInputAction.done,
            enabled: !submit.busy,
            onSubmitted: (_) => _submit(),
          ),
          if (_validation != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayMessage(text: _validation!, kind: RelayMessageKind.error),
          ],
          if (submit.failure != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayMessage(
              text: relayFailureText(submit.failure!),
              kind: RelayMessageKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: 'Create account',
            busy: submit.busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          TextButton(
            onPressed: submit.busy ? null : () => context.go(AppRoutes.login),
            child: const Text('I already have an account'),
          ),
        ],
      ),
    );
  }
}
