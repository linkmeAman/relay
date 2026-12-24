import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/auth_providers.dart';
import '../../application/session_controller.dart';
import '../widgets/handle_input_formatter.dart';
import '../widgets/server_chip.dart';
import '../widgets/server_sheet.dart';

/// Sign in (`design/13` §5): username and password, the error banner with
/// its action, and the ways to sign-up, verify and reset. Entering or
/// resending an email code is always offered, whatever the login answered
/// (ADR-050). [handle] prefills the username and [verified] shows the "Email
/// verified" banner; the password is never carried over.
class SignInScreen extends ConsumerStatefulWidget {
  const SignInScreen({
    super.key,
    this.handle,
    this.verified = false,
    this.releaseMode = kReleaseMode,
  });

  final String? handle;
  final bool verified;

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  @override
  ConsumerState<SignInScreen> createState() => _SignInScreenState();
}

class _SignInScreenState extends ConsumerState<SignInScreen> {
  late final _handle = TextEditingController(
    text: AuthFieldRules.normalizeHandle(widget.handle ?? ''),
  );
  final _password = TextEditingController();
  final _passwordFocus = FocusNode();

  /// Field errors show once the form was submitted, then follow each edit.
  bool _submitted = false;

  /// The session failure is shown only after this screen tried to sign in,
  /// never a stale one from before.
  bool _attempted = false;
  bool _submitting = false;
  RelayFailure? _localFailure;

  @override
  void dispose() {
    _handle.dispose();
    _password.dispose();
    _passwordFocus.dispose();
    super.dispose();
  }

  String? _handleError(AppLocalizations l10n) {
    if (!_submitted) return null;
    final handle = _handle.text;
    if (handle.isEmpty) return l10n.validationRequired;
    return AuthFieldRules.isHandle(handle)
        ? null
        : l10n.validationHandleInvalid;
  }

  String? _passwordError(AppLocalizations l10n) {
    if (!_submitted) return null;
    return _password.text.isEmpty ? l10n.validationRequired : null;
  }

  Future<void> _submit() async {
    if (_submitting) return;
    final l10n = AppLocalizations.of(context);
    setState(() => _submitted = true);
    if (_handleError(l10n) != null || _passwordError(l10n) != null) return;
    if (ref.read(sessionControllerProvider).busy) return;
    // Guard before the first await: session.busy is only set inside
    // login(), after ensureServer(), so rapid taps could otherwise run
    // concurrent logins and the server chip stays disabled throughout.
    setState(() {
      _submitting = true;
      _localFailure = null;
    });
    try {
      if (!await ensureServer(context, ref, releaseMode: widget.releaseMode)) {
        return;
      }
      if (!mounted) return;
      final session = ref.read(sessionControllerProvider.notifier);
      final serverUrl = await session.savedServerUrl();
      if (!mounted) return;
      setState(() => _attempted = true);
      await session.login(
        serverUrl: serverUrl,
        handle: _handle.text,
        password: _password.text,
      );
    } on Object {
      if (mounted) {
        setState(() {
          _attempted = false;
          _localFailure = const RelayFailure(RelayErrorCode.internal);
        });
      }
    } finally {
      if (mounted) {
        setState(() => _submitting = false);
      } else {
        _submitting = false;
      }
    }
  }

  Widget _failureBanner(AppLocalizations l10n, RelayFailure failure) {
    final address = ref.watch(savedServerUrlProvider).value;
    final (String? label, VoidCallback? action) = switch (failure.code) {
      RelayErrorCode.deviceLimit => (
        l10n.actionResetPassword,
        () => context.pushNamed(AppRoutes.forgotPasswordName),
      ),
      RelayErrorCode.network => (
        l10n.actionServer,
        () => showServerSheet(context, releaseMode: widget.releaseMode),
      ),
      _ => (null, null),
    };
    return RelayBanner(
      message: relayFailureText(
        l10n,
        failure,
        serverAddress: address,
        context: RelayErrorContext.signIn,
      ),
      kind: RelayBannerKind.error,
      actionLabel: label,
      onAction: action,
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final session = ref.watch(sessionControllerProvider);
    final busy = _submitting || session.busy;
    final failure = busy
        ? null
        : (_localFailure ?? (_attempted ? session.failure : null));
    return RelayScaffold(
      bottomBar: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayButton(
            label: l10n.actionSignIn,
            size: RelayButtonSize.large,
            expand: true,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.xs),
          RelayButton(
            label: l10n.signInCreateAccount,
            variant: RelayButtonVariant.text,
            expand: true,
            onPressed: busy
                ? null
                : () => context.pushReplacementNamed(AppRoutes.signUpName),
          ),
          // One screen does both; each has its own label (design/13 §5).
          Wrap(
            alignment: WrapAlignment.center,
            children: [
              for (final label in [
                l10n.signInEnterCode,
                l10n.actionSendNewCode,
              ])
                RelayButton(
                  label: label,
                  variant: RelayButtonVariant.text,
                  onPressed: busy
                      ? null
                      : () => context.pushNamed(AppRoutes.verifyEmailName),
                ),
            ],
          ),
          ServerChip(releaseMode: widget.releaseMode, enabled: !busy),
        ],
      ),
      child: AutofillGroup(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            RelayStepHeader(title: l10n.signInTitle, body: l10n.signInBody),
            const SizedBox(height: RelaySpacing.xl),
            if (session.credentialsNotCleared) ...[
              RelayBanner(
                message: l10n.bannerCredentialsNotCleared,
                kind: RelayBannerKind.warning,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            if (widget.verified && failure == null) ...[
              RelayBanner(
                // Verify email knows no handle; sign-up always passes one.
                message: (widget.handle ?? '').isEmpty
                    ? l10n.bannerVerifiedChosenPassword
                    : l10n.bannerVerifiedSignIn,
                kind: RelayBannerKind.success,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            if (failure != null) ...[
              _failureBanner(l10n, failure),
              const SizedBox(height: RelaySpacing.lg),
            ],
            RelayTextField(
              label: l10n.fieldUsername,
              controller: _handle,
              exactText: true,
              prefixText: '@',
              error: _handleError(l10n),
              autofocus: _handle.text.isEmpty,
              inputFormatters: const [HandleInputFormatter()],
              autofillHints: const [AutofillHints.username],
              textInputAction: TextInputAction.next,
              enabled: !busy,
              onChanged: (_) {
                if (_submitted) setState(() {});
              },
              onSubmitted: (_) => _passwordFocus.requestFocus(),
            ),
            const SizedBox(height: RelaySpacing.md),
            RelayTextField(
              label: l10n.fieldPassword,
              controller: _password,
              focusNode: _passwordFocus,
              autofocus: _handle.text.isNotEmpty,
              obscureText: true,
              showPasswordLabel: l10n.a11yShowPassword,
              hidePasswordLabel: l10n.a11yHidePassword,
              error: _passwordError(l10n),
              autofillHints: const [AutofillHints.password],
              textInputAction: TextInputAction.done,
              enabled: !busy,
              onChanged: (_) {
                if (_submitted) setState(() {});
              },
              onSubmitted: (_) => _submit(),
            ),
            Align(
              alignment: AlignmentDirectional.centerEnd,
              child: RelayButton(
                label: l10n.actionForgotPassword,
                variant: RelayButtonVariant.text,
                onPressed: busy
                    ? null
                    : () => context.pushNamed(AppRoutes.forgotPasswordName),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
