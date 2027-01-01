import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_code_field.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/code_entry_controller.dart';
import '../widgets/auth_failure_banner.dart';
import '../widgets/auth_header.dart';
import '../widgets/code_focus.dart';
import '../widgets/resend_countdown.dart';
import '../widgets/verify_email_form.dart';

/// Verify email, the "verify later" path (`design/13` §6): the email
/// (prefilled from `?email=`), "Send me a code" with the 60 s cooldown, the
/// code field and the newly chosen password, which starts blank. A complete
/// code moves on to the password; only the button submits (ADR-051). After
/// `handle_taken` it also asks for another handle. Success opens Sign in
/// with the "Email verified" banner; it knows no handle, so it never signs
/// in by itself.
class VerifyEmailScreen extends ConsumerStatefulWidget {
  const VerifyEmailScreen({
    super.key,
    this.email,
    this.releaseMode = kReleaseMode,
  });

  /// Prefills the email field from `/verify-email?email=` (`design/12` §2).
  final String? email;

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  @override
  ConsumerState<VerifyEmailScreen> createState() => _VerifyEmailScreenState();
}

class _VerifyEmailScreenState extends ConsumerState<VerifyEmailScreen>
    with ResendCountdown, VerifyEmailForm {
  late final _email = TextEditingController(text: widget.email ?? '');
  bool _showEmailError = false;

  /// The address the last code was requested for, which the "on its way"
  /// message belongs to; null before the first request.
  String? _codeAddress;

  /// The cooldown of the typed address; another address may ask at once.
  int get _secondsLeft => resendSecondsFor(_email.text);

  @override
  void dispose() {
    _email.dispose();
    super.dispose();
  }

  /// The trimmed email, or null after showing its error.
  String? _validEmail() {
    final email = _email.text.trim();
    if (AuthFieldRules.isEmail(email)) return email;
    setState(() => _showEmailError = true);
    return null;
  }

  Future<void> _sendCode() async {
    final email = _validEmail();
    if (email == null) return;
    if (!await resendCode(email) || !mounted) return;
    setState(() => _codeAddress = emailKey(email));
  }

  void _onEmailChanged(String _) {
    // The error, the countdown and the message follow the address.
    if (_codeAddress != null && emailKey(_email.text) != _codeAddress) {
      ScaffoldMessenger.of(context).hideCurrentSnackBar();
    }
    setState(() {});
  }

  Future<void> _submit() async {
    final email = _validEmail();
    if (email == null) return;
    await submitVerification(
      email: email,
      onVerified: (_, _) {
        RelayHaptics.success();
        context.pushReplacementNamed(
          AppRoutes.signInName,
          queryParameters: {AppRoutes.verifiedParam: '1'},
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final entry = ref.watch(
      codeEntryControllerProvider(VerifyEmailForm.purpose),
    );
    final failure =
        entry.failure?.code == RelayErrorCode.handleTaken &&
            !asksHandle(_email.text)
        ? null
        : entry.failure;
    final wrongCode = failure?.code == RelayErrorCode.invalidCode;
    final emailError =
        _showEmailError && !AuthFieldRules.isEmail(_email.text.trim())
        ? l10n.validationEmailInvalid
        : null;
    return RelayScaffold(
      bottomBar: RelayButton(
        label: l10n.actionVerifyEmailSetPassword,
        size: RelayButtonSize.large,
        expand: true,
        loading: entry.busy,
        onPressed: formReady(_email.text) && !entry.resending ? _submit : null,
      ),
      child: AutofillGroup(
        // A password that was not accepted is never offered for saving.
        onDisposeAction: AutofillContextAction.cancel,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AuthHeader(
              icon: Icons.mail_outline_rounded,
              colors: RelaySemanticColors.of(context).stepNow,
              title: l10n.verifyLaterScreenTitle,
              body: '${l10n.verifyLaterScreenBody} ${l10n.authCodeHelp}',
            ),
            const SizedBox(height: RelaySpacing.xl),
            if (failure != null && !wrongCode) ...[
              AuthFailureBanner(
                failure: failure,
                errorContext: RelayErrorContext.code,
                releaseMode: widget.releaseMode,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            if (asksHandle(_email.text)) ...[
              ReplacementHandleField(
                controller: handleText,
                focusNode: handleFocus,
                enabled: !entry.busy,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            RelayTextField(
              label: l10n.fieldEmail,
              controller: _email,
              exactText: true,
              error: emailError,
              autofocus: _email.text.isEmpty,
              // Also while a code is requested: the answer is for this address.
              enabled: !entry.busy && !entry.resending,
              keyboardType: TextInputType.emailAddress,
              autofillHints: const [AutofillHints.email],
              textInputAction: TextInputAction.next,
              onChanged: _onEmailChanged,
              onSubmitted: (_) => CodeFocus.refocus(codeFocus),
            ),
            if (!wrongCode)
              ResendCodeButton(
                secondsLeft: _secondsLeft,
                label: l10n.actionSendMeCode,
                loading: entry.resending,
                onPressed: entry.busy ? null : _sendCode,
              ),
            const SizedBox(height: RelaySpacing.lg),
            CodeFocus(
              node: codeFocus,
              child: RelayCodeField(
                controller: codeText,
                onCompleted: (_) => focusPassword(),
                autofocus: _email.text.isNotEmpty,
                enabled: !entry.busy && !entry.resending,
                error: wrongCode ? l10n.errorInvalidCode : null,
                semanticsLabel: l10n.codeFieldLabel,
              ),
            ),
            if (wrongCode)
              ResendCodeButton(
                secondsLeft: _secondsLeft,
                label: l10n.actionSendNewCode,
                loading: entry.resending,
                onPressed: entry.busy ? null : _sendCode,
              ),
            const SizedBox(height: RelaySpacing.lg),
            ChoosePasswordFields(
              controller: passwordText,
              focusNode: passwordFocus,
              enabled: !entry.busy,
            ),
          ],
        ),
      ),
    );
  }
}
