import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_code_field.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/code_entry_controller.dart';
import '../../application/mask_email.dart';
import '../widgets/auth_failure_banner.dart';
import '../widgets/auth_header.dart';
import '../widgets/auth_step_bar.dart';
import '../widgets/code_focus.dart';
import '../widgets/password_rule.dart';
import '../widgets/resend_countdown.dart';
import '../widgets/reset_steps.dart';
import '../widgets/verify_email_form.dart' show codeLength;

/// Reset password (`design/13` §8): the emailed code (no auto-submit; the
/// sixth digit moves to the password), the new password with its length
/// rule, and the resend cooldown. Success replaces the form with "Password
/// updated" on the same route, which offers email verification to everyone:
/// a reset never verifies and never says whether that is still needed
/// (ADR-051). Without `?email=` it asks for the email.
class ResetPasswordScreen extends ConsumerStatefulWidget {
  const ResetPasswordScreen({
    super.key,
    this.email,
    this.releaseMode = kReleaseMode,
  });

  /// The address the code went to, from `/reset-password?email=`.
  final String? email;

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  @override
  ConsumerState<ResetPasswordScreen> createState() =>
      _ResetPasswordScreenState();
}

class _ResetPasswordScreenState extends ConsumerState<ResetPasswordScreen>
    with ResendCountdown {
  static const _purpose = CodePurpose.resetPassword;

  // An invalid ?email= asks again (prefilled) so it can be corrected,
  // instead of hiding the only editable field behind a dead end.
  late final bool _askEmail = !AuthFieldRules.isEmail(
    (widget.email ?? '').trim(),
  );
  late final _email = TextEditingController(text: widget.email?.trim() ?? '');
  final _code = TextEditingController();
  final _password = TextEditingController();
  final _codeFocus = FocusNode(debugLabel: 'reset code');
  final _passwordFocus = FocusNode();
  bool _showEmailError = false;

  @override
  void initState() {
    super.initState();
    _code.addListener(_rebuild);
    _password.addListener(_rebuild);
    if (!_askEmail) startResendCountdown();
  }

  @override
  void dispose() {
    _code
      ..removeListener(_rebuild)
      ..clear();
    _password
      ..removeListener(_rebuild)
      ..clear();
    _code.dispose();
    _password.dispose();
    _email.dispose();
    _codeFocus.dispose();
    _passwordFocus.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  CodeEntryController get _controller =>
      ref.read(codeEntryControllerProvider(_purpose).notifier);

  bool get _passwordOk =>
      AuthFieldRules.passwordLength(_password.text) == PasswordLength.ok;

  String? _validEmail() {
    final email = _email.text.trim();
    if (AuthFieldRules.isEmail(email)) return email;
    setState(() => _showEmailError = true);
    return null;
  }

  Future<void> _resend() async {
    final email = _validEmail();
    if (email == null) return;
    final l10n = AppLocalizations.of(context);
    final ok = await _controller.resend(email);
    if (!mounted || !ok) return;
    startResendCountdown();
    RelaySnackbar.show(context, message: l10n.codeResent);
  }

  Future<void> _submit() async {
    final email = _validEmail();
    if (email == null || _code.text.length < codeLength || !_passwordOk) {
      return;
    }
    final ok = await _controller.verify(
      email,
      _code.text,
      newPassword: _password.text,
    );
    if (!mounted) return;
    if (ok) {
      _code.clear();
      _password.clear();
      RelayHaptics.success();
      return;
    }
    if (ref.read(codeEntryControllerProvider(_purpose)).failure?.code ==
        RelayErrorCode.invalidCode) {
      RelayHaptics.error();
      _code.clear();
      CodeFocus.refocus(_codeFocus);
    }
  }

  Widget _done(AppLocalizations l10n) {
    return RelayScaffold(
      bottomBar: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayButton(
            label: l10n.actionSignIn,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: () => context.goNamed(AppRoutes.signInName),
          ),
          const SizedBox(height: RelaySpacing.xs),
          RelayButton(
            label: l10n.signInEnterCode,
            variant: RelayButtonVariant.text,
            expand: true,
            onPressed: () => pushOnce(
              context,
              AppRoutes.verifyEmailName,
              queryParameters: {AppRoutes.emailParam: _email.text.trim()},
            ),
          ),
        ],
      ),
      child: Semantics(
        liveRegion: true,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const Center(
              child: RelayIllustration(
                kind: RelayIllustrationKind.success,
                size: RelaySize.illustrationCompact,
              ),
            ),
            RelayStepHeader(
              title: l10n.resetDoneTitle,
              body: l10n.resetDoneBody,
            ),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final entry = ref.watch(codeEntryControllerProvider(_purpose));
    if (entry.done) return _done(l10n);
    final failure = entry.failure;
    final code = failure?.code;
    final wrongCode = code == RelayErrorCode.invalidCode;
    final badPassword =
        code == RelayErrorCode.invalidRequest ||
        code == RelayErrorCode.invalidInput;
    final passwordError = badPassword
        ? relayFailureText(
            l10n,
            failure!,
            context: RelayErrorContext.resetPassword,
          )
        : AuthFieldRules.passwordLength(_password.text) ==
              PasswordLength.tooLong
        ? l10n.validationPasswordTooLong
        : null;
    final whatToEnter = _askEmail
        ? l10n.resetAskBody
        : l10n.resetBody(maskEmail(_email.text));
    return RelayScaffold(
      showAppBar: false,
      topBanner: const AuthStepBar(step: 2, count: ResetSteps.count),
      bottomBar: RelayButton(
        label: l10n.actionSetNewPassword,
        size: RelayButtonSize.large,
        expand: true,
        loading: entry.busy,
        onPressed:
            _code.text.length == codeLength && _passwordOk && !entry.resending
            ? _submit
            : null,
      ),
      child: AutofillGroup(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AuthHeader(
              icon: Icons.lock_outline_rounded,
              colors: RelaySemanticColors.of(context).stepDone,
              title: l10n.resetTitle,
              body: '$whatToEnter ${l10n.authCodeHelp}',
            ),
            const SizedBox(height: RelaySpacing.xl),
            if (failure != null && !wrongCode && !badPassword) ...[
              AuthFailureBanner(
                failure: failure,
                errorContext: RelayErrorContext.resetPassword,
                releaseMode: widget.releaseMode,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            if (_askEmail) ...[
              RelayTextField(
                label: l10n.fieldEmail,
                controller: _email,
                exactText: true,
                error:
                    _showEmailError &&
                        !AuthFieldRules.isEmail(_email.text.trim())
                    ? l10n.validationEmailInvalid
                    : null,
                autofocus: true,
                enabled: !entry.busy,
                keyboardType: TextInputType.emailAddress,
                autofillHints: const [AutofillHints.email],
                textInputAction: TextInputAction.next,
                onChanged: (_) {
                  if (_showEmailError) setState(() {});
                },
                onSubmitted: (_) => CodeFocus.refocus(_codeFocus),
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            CodeFocus(
              node: _codeFocus,
              child: RelayCodeField(
                controller: _code,
                // No auto-submit: the sixth digit moves on to the password.
                onCompleted: (_) => _passwordFocus.requestFocus(),
                autofocus: !_askEmail,
                enabled: !entry.busy,
                error: wrongCode ? l10n.errorInvalidCode : null,
                semanticsLabel: l10n.codeFieldLabel,
              ),
            ),
            ResendCodeButton(
              secondsLeft: resendSecondsLeft,
              label: wrongCode ? l10n.actionSendNewCode : l10n.actionResendCode,
              loading: entry.resending,
              onPressed: entry.busy ? null : _resend,
            ),
            const SizedBox(height: RelaySpacing.lg),
            RelayTextField(
              label: l10n.fieldNewPassword,
              controller: _password,
              focusNode: _passwordFocus,
              obscureText: true,
              showPasswordLabel: l10n.a11yShowPassword,
              hidePasswordLabel: l10n.a11yHidePassword,
              error: passwordError,
              enabled: !entry.busy,
              autofillHints: const [AutofillHints.newPassword],
              textInputAction: TextInputAction.done,
              onSubmitted: (_) => _submit(),
            ),
            const SizedBox(height: RelaySpacing.sm),
            PasswordRule(
              met:
                  AuthFieldRules.passwordLength(_password.text) ==
                  PasswordLength.ok,
            ),
          ],
        ),
      ),
    );
  }
}
