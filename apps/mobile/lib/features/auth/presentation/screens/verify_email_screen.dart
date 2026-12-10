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
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/code_entry_controller.dart';
import '../widgets/auth_failure_banner.dart';
import '../widgets/code_focus.dart';
import '../widgets/resend_countdown.dart';
import '../widgets/sign_up_code_step.dart' show codeLength;

/// Verify email, the "verify later" path (`design/13` §6): the email
/// (prefilled from `?email=`), "Send me a code" with the 60 s cooldown, and
/// the code field that submits on its sixth digit. Success opens Sign in
/// with the "Email verified" banner.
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
    with ResendCountdown {
  static const _purpose = CodePurpose.verifyEmail;

  late final _email = TextEditingController(text: widget.email ?? '');
  final _code = TextEditingController();
  final _codeFocus = FocusNode(debugLabel: 'verify code');
  bool _showEmailError = false;

  @override
  void initState() {
    super.initState();
    _code.addListener(_rebuild);
  }

  @override
  void dispose() {
    _code
      ..removeListener(_rebuild)
      ..dispose();
    _email.dispose();
    _codeFocus.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  CodeEntryController get _controller =>
      ref.read(codeEntryControllerProvider(_purpose).notifier);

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
    final l10n = AppLocalizations.of(context);
    final ok = await _controller.resend(email);
    if (!mounted || !ok) return;
    startResendCountdown();
    RelaySnackbar.show(context, message: l10n.codeResent);
  }

  Future<void> _verify(String code) async {
    if (code.length < codeLength) return;
    final email = _validEmail();
    if (email == null) return;
    final ok = await _controller.verify(email, code);
    if (!mounted) return;
    if (ok) {
      RelayHaptics.success();
      context.pushReplacementNamed(
        AppRoutes.signInName,
        queryParameters: {AppRoutes.verifiedParam: '1'},
      );
      return;
    }
    if (ref.read(codeEntryControllerProvider(_purpose)).failure?.code ==
        RelayErrorCode.invalidCode) {
      RelayHaptics.error();
      _code.clear();
    }
    CodeFocus.refocus(_codeFocus);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final entry = ref.watch(codeEntryControllerProvider(_purpose));
    final failure = entry.failure;
    final wrongCode = failure?.code == RelayErrorCode.invalidCode;
    final emailError =
        _showEmailError && !AuthFieldRules.isEmail(_email.text.trim())
        ? l10n.validationEmailInvalid
        : null;
    return RelayScaffold(
      bottomBar: RelayButton(
        label: l10n.actionVerify,
        size: RelayButtonSize.large,
        expand: true,
        loading: entry.busy,
        onPressed: _code.text.length == codeLength
            ? () => _verify(_code.text)
            : null,
      ),
      child: AutofillGroup(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            RelayStepHeader(
              title: l10n.verifyLaterScreenTitle,
              body: l10n.verifyLaterScreenBody,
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
            RelayTextField(
              label: l10n.fieldEmail,
              controller: _email,
              error: emailError,
              autofocus: _email.text.isEmpty,
              enabled: !entry.busy,
              keyboardType: TextInputType.emailAddress,
              autofillHints: const [AutofillHints.email],
              textInputAction: TextInputAction.next,
              onChanged: (_) {
                if (_showEmailError) setState(() {});
              },
              onSubmitted: (_) => CodeFocus.refocus(_codeFocus),
            ),
            if (!wrongCode)
              ResendCodeButton(
                secondsLeft: resendSecondsLeft,
                label: l10n.actionSendMeCode,
                loading: entry.resending,
                onPressed: entry.busy ? null : _sendCode,
              ),
            const SizedBox(height: RelaySpacing.lg),
            CodeFocus(
              node: _codeFocus,
              child: RelayCodeField(
                controller: _code,
                onCompleted: _verify,
                autofocus: _email.text.isNotEmpty,
                enabled: !entry.busy,
                error: wrongCode ? l10n.errorInvalidCode : null,
                semanticsLabel: l10n.codeFieldLabel,
              ),
            ),
            if (wrongCode)
              ResendCodeButton(
                secondsLeft: resendSecondsLeft,
                label: l10n.actionSendNewCode,
                loading: entry.resending,
                onPressed: entry.busy ? null : _sendCode,
              ),
          ],
        ),
      ),
    );
  }
}
