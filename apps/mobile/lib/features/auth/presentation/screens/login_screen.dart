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
import '../../application/session_controller.dart';

class LoginScreen extends ConsumerStatefulWidget {
  const LoginScreen({super.key});

  @override
  ConsumerState<LoginScreen> createState() => _LoginScreenState();
}

class _LoginScreenState extends ConsumerState<LoginScreen> {
  final _serverUrl = TextEditingController(
    text: SessionController.defaultServerUrl,
  );
  final _handle = TextEditingController();
  final _password = TextEditingController();
  String? _validation;

  @override
  void initState() {
    super.initState();
    _loadServerUrl();
  }

  Future<void> _loadServerUrl() async {
    final url = await ref
        .read(sessionControllerProvider.notifier)
        .savedServerUrl();
    if (!mounted) return;
    _serverUrl.text = url;
  }

  @override
  void dispose() {
    _serverUrl.dispose();
    _handle.dispose();
    _password.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final serverUrl = _serverUrl.text.trim();
    final handle = _handle.text.trim();
    final password = _password.text;
    if (serverUrl.isEmpty || handle.isEmpty || password.isEmpty) {
      setState(
        () => _validation =
            'Enter the server address, your handle and your password.',
      );
      return;
    }
    setState(() => _validation = null);
    await ref
        .read(sessionControllerProvider.notifier)
        .login(serverUrl: serverUrl, handle: handle, password: password);
  }

  Future<void> _openSignedOutRoute(String routeName) async {
    await ref
        .read(sessionControllerProvider.notifier)
        .saveServerUrl(_serverUrl.text);
    if (!mounted) return;
    context.goNamed(routeName);
  }

  @override
  Widget build(BuildContext context) {
    final session = ref.watch(sessionControllerProvider);
    final busy = session.busy;
    final failure = session.failure;
    return RelayScaffold(
      title: 'Relay',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('Sign in', style: Theme.of(context).textTheme.titleLarge),
          const SizedBox(height: RelaySpacing.lg),
          RelayTextField(
            label: 'Server address',
            controller: _serverUrl,
            keyboardType: TextInputType.url,
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Handle',
            controller: _handle,
            autofillHints: const [AutofillHints.username],
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: 'Password',
            controller: _password,
            obscureText: true,
            autofillHints: const [AutofillHints.password],
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onSubmitted: (_) => _submit(),
          ),
          if (_validation != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(message: _validation!, kind: RelayBannerKind.error),
          ],
          if (failure != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: relayFailureText(failure),
              kind: RelayBannerKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(label: 'Sign in', loading: busy, onPressed: _submit),
          const SizedBox(height: RelaySpacing.sm),
          Wrap(
            spacing: RelaySpacing.sm,
            runSpacing: RelaySpacing.xs,
            children: [
              TextButton(
                onPressed: busy
                    ? null
                    : () => _openSignedOutRoute(AppRoutes.registerName),
                child: const Text('Create account'),
              ),
              TextButton(
                onPressed: busy
                    ? null
                    : () => _openSignedOutRoute(AppRoutes.verifyEmailName),
                child: const Text('Verify email'),
              ),
              TextButton(
                onPressed: busy
                    ? null
                    : () => _openSignedOutRoute(AppRoutes.forgotPasswordName),
                child: const Text('Forgot password'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
