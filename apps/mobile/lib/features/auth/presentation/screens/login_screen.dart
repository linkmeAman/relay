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
import '../../application/session_controller.dart';
import '../widgets/auth_server_address_field.dart';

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
  final _passwordFocus = FocusNode();

  /// Errors are shown once the form has been submitted, then follow each change.
  bool _submitted = false;
  RelayFieldError? _handleError;
  RelayFieldError? _passwordError;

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
    _passwordFocus.dispose();
    super.dispose();
  }

  void _validate() {
    setState(() {
      _handleError = RelayValidators.handle(_handle.text);
      _passwordError = RelayValidators.password(_password.text);
    });
  }

  Future<void> _submit() async {
    setState(() => _submitted = true);
    _validate();
    if (_handleError != null || _passwordError != null) return;
    await ref
        .read(sessionControllerProvider.notifier)
        .login(
          serverUrl: _serverUrl.text.trim(),
          handle: _handle.text.trim(),
          password: _password.text,
        );
  }

  /// Forgot password and Verify email open over Sign in, so back returns
  /// here; Create account replaces it (`design/12` §4).
  Future<void> _openSignedOutRoute(String routeName) async {
    await ref
        .read(sessionControllerProvider.notifier)
        .saveServerUrl(_serverUrl.text);
    if (!mounted) return;
    if (routeName == AppRoutes.signUpName) {
      context.pushReplacementNamed(routeName);
    } else {
      context.pushNamed(routeName);
    }
  }

  String? _errorText(RelayFieldError? error, AppLocalizations l10n) {
    if (error == null) return null;
    return switch (error) {
      RelayFieldError.required => l10n.validationRequired,
      RelayFieldError.handleFormat => l10n.validationHandleInvalid,
      RelayFieldError.emailFormat => l10n.validationEmailInvalid,
      RelayFieldError.passwordLength => l10n.validationPasswordLength,
      RelayFieldError.mismatch => l10n.validationPasswordMismatch,
    };
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final session = ref.watch(sessionControllerProvider);
    final busy = session.busy;
    final failure = session.failure;
    return RelayScaffold(
      title: l10n.appTitle,
      showAppBar: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayHeader(
            appName: l10n.appTitle,
            title: l10n.signInTitle,
            subtitle: l10n.appTagline,
          ),
          const SizedBox(height: RelaySpacing.xl),

          RelayTextField(
            label: l10n.fieldHandle,
            controller: _handle,
            error: _submitted ? _errorText(_handleError, l10n) : null,
            autofillHints: const [AutofillHints.username],
            textInputAction: TextInputAction.next,
            enabled: !busy,
            onChanged: _submitted ? (_) => _validate() : null,
            onSubmitted: (_) => _passwordFocus.requestFocus(),
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldPassword,
            controller: _password,
            focusNode: _passwordFocus,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            error: _submitted ? _errorText(_passwordError, l10n) : null,
            autofillHints: const [AutofillHints.password],
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onChanged: _submitted ? (_) => _validate() : null,
            onSubmitted: (_) => _submit(),
          ),
          if (failure != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: relayFailureText(
                l10n,
                failure,
                serverAddress: _serverUrl.text,
              ),
              kind: RelayBannerKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.sm),
          ExpansionTile(
            title: Text(l10n.actionOpenAdvanced),
            tilePadding: EdgeInsets.zero,
            childrenPadding: const EdgeInsets.only(bottom: RelaySpacing.md),
            children: [
              AuthServerAddressField(
                controller: _serverUrl,
                enabled: !busy,
                onSubmitted: _submit,
              ),
            ],
          ),
          const SizedBox(height: RelaySpacing.md),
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
                    : () => _openSignedOutRoute(AppRoutes.signUpName),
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
