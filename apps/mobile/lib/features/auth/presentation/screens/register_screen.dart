import 'package:flutter/services.dart';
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
import '../../application/register_controller.dart';
import '../../application/session_controller.dart';
import '../widgets/auth_server_address_field.dart';
import 'check_email_screen.dart';

class RegisterScreen extends ConsumerStatefulWidget {
  const RegisterScreen({super.key});

  @override
  ConsumerState<RegisterScreen> createState() => _RegisterScreenState();
}

class _RegisterScreenState extends ConsumerState<RegisterScreen> {
  final _serverUrl = TextEditingController(
    text: SessionController.defaultServerUrl,
  );
  final _handle = TextEditingController();
  final _email = TextEditingController();
  final _password = TextEditingController();

  /// Set once the account exists; the screen then shows the check-email step.
  String? _registeredEmail;
  final _confirm = TextEditingController();
  final _emailFocus = FocusNode();
  final _passwordFocus = FocusNode();
  final _confirmFocus = FocusNode();

  bool _submitted = false;
  RelayFieldError? _handleError;
  RelayFieldError? _emailError;
  RelayFieldError? _passwordError;
  RelayFieldError? _confirmError;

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
    _email.dispose();
    _password.dispose();
    _confirm.dispose();
    _emailFocus.dispose();
    _passwordFocus.dispose();
    _confirmFocus.dispose();
    super.dispose();
  }

  void _validate() {
    setState(() {
      _handleError = RelayValidators.handle(_handle.text.trim());
      _emailError = RelayValidators.email(_email.text.trim());
      _passwordError = RelayValidators.password(_password.text);
      _confirmError = RelayValidators.confirmation(
        _confirm.text,
        _password.text,
      );
    });
  }

  bool get _valid =>
      _handleError == null &&
      _emailError == null &&
      _passwordError == null &&
      _confirmError == null;

  Future<void> _submit() async {
    setState(() => _submitted = true);
    _validate();
    if (!_valid) return;
    // The address typed on this screen is the one the new account uses.
    await ref
        .read(sessionControllerProvider.notifier)
        .saveServerUrl(_serverUrl.text);
    if (!mounted) return;
    final ok = await ref
        .read(registerControllerProvider.notifier)
        .register(
          handle: _handle.text.trim(),
          email: _email.text.trim(),
          password: _password.text,
        );
    if (!mounted || !ok) return;
    // The check-email step is part of sign-up, not a route (`design/12` §2).
    setState(() => _registeredEmail = _email.text.trim());
  }

  /// Keeps the typed address for sign-in, which prefills it in turn.
  Future<void> _openSignIn() async {
    await ref
        .read(sessionControllerProvider.notifier)
        .saveServerUrl(_serverUrl.text);
    if (!mounted) return;
    context.pushReplacementNamed(AppRoutes.signInName);
  }

  /// The handle field lower-cases as the user types, keeping the caret at the
  /// end when the text actually changed.
  void _onHandleChanged(String value) {
    final lowered = RelayValidators.lowercasedHandle(value);
    if (lowered != value) {
      _handle.value = TextEditingValue(
        text: lowered,
        selection: TextSelection.collapsed(offset: lowered.length),
      );
    }
    if (_submitted) _validate();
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
    final registeredEmail = _registeredEmail;
    if (registeredEmail != null) {
      return CheckEmailScreen(email: registeredEmail);
    }
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(registerControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    return RelayScaffold(
      title: l10n.createAccountTitle,
      showAppBar: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayHeader(
            appName: l10n.appTitle,
            title: l10n.createAccountTitle,
            subtitle: l10n.appTagline,
          ),
          const SizedBox(height: RelaySpacing.xl),
          RelayTextField(
            label: l10n.fieldHandle,
            controller: _handle,
            helper: l10n.validationHandleInvalid,
            error: _submitted ? _errorText(_handleError, l10n) : null,
            inputFormatters: [
              FilteringTextInputFormatter.allow(RegExp('[a-zA-Z0-9_]')),
            ],
            autofillHints: const [AutofillHints.newUsername],
            textInputAction: TextInputAction.next,
            enabled: !busy,
            onChanged: _onHandleChanged,
            onSubmitted: (_) => _emailFocus.requestFocus(),
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldEmail,
            controller: _email,
            focusNode: _emailFocus,
            keyboardType: TextInputType.emailAddress,
            error: _submitted ? _errorText(_emailError, l10n) : null,
            autofillHints: const [AutofillHints.email],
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
            helper: l10n.validationPasswordLength,
            error: _submitted ? _errorText(_passwordError, l10n) : null,
            autofillHints: const [AutofillHints.newPassword],
            textInputAction: TextInputAction.next,
            enabled: !busy,
            onChanged: _submitted ? (_) => _validate() : null,
            onSubmitted: (_) => _confirmFocus.requestFocus(),
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldConfirmPassword,
            controller: _confirm,
            focusNode: _confirmFocus,
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            error: _submitted ? _errorText(_confirmError, l10n) : null,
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
          AuthServerAddressField(
            controller: _serverUrl,
            enabled: !busy,
            onSubmitted: _submit,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayButton(
            label: l10n.actionCreateAccount,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionIAlreadyHaveAccount,
            variant: RelayButtonVariant.text,
            onPressed: busy ? null : _openSignIn,
          ),
        ],
      ),
    );
  }
}
