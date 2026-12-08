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
import '../../application/session_controller.dart';

class LoginScreen extends ConsumerStatefulWidget {
  const LoginScreen({super.key});

  @override
  ConsumerState<LoginScreen> createState() => _LoginScreenState();
}

/// Which inline message the form shows; localized when it is rendered so the
/// text follows the device language (UID-014).
enum _LoginError { empty }

class _LoginScreenState extends ConsumerState<LoginScreen> {
  final _serverUrl = TextEditingController(
    text: SessionController.defaultServerUrl,
  );
  final _handle = TextEditingController();
  final _password = TextEditingController();
  _LoginError? _validation;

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
      setState(() => _validation = _LoginError.empty);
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
    final l10n = AppLocalizations.of(context);
    final session = ref.watch(sessionControllerProvider);
    final busy = session.busy;
    final failure = session.failure;
    final validation = _validation;
    return RelayScaffold(
      title: l10n.appTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(l10n.signInTitle, style: Theme.of(context).textTheme.titleLarge),
          const SizedBox(height: RelaySpacing.lg),
          RelayTextField(
            label: l10n.fieldServerAddress,
            controller: _serverUrl,
            keyboardType: TextInputType.url,
            textInputAction: TextInputAction.next,
            enabled: !busy,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldHandle,
            controller: _handle,
            autofillHints: const [AutofillHints.username],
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
            autofillHints: const [AutofillHints.password],
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onSubmitted: (_) => _submit(),
          ),
          if (validation != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: l10n.validationLoginEmpty,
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
            label: l10n.actionSignIn,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          Wrap(
            spacing: RelaySpacing.sm,
            runSpacing: RelaySpacing.xs,
            children: [
              TextButton(
                onPressed: busy
                    ? null
                    : () => _openSignedOutRoute(AppRoutes.registerName),
                child: Text(l10n.actionCreateAccount),
              ),
              TextButton(
                onPressed: busy
                    ? null
                    : () => _openSignedOutRoute(AppRoutes.verifyEmailName),
                child: Text(l10n.verifyEmailTitle),
              ),
              TextButton(
                onPressed: busy
                    ? null
                    : () => _openSignedOutRoute(AppRoutes.forgotPasswordName),
                child: Text(l10n.forgotPasswordTitle),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
