import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_code_field.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_providers.dart';
import '../../application/code_entry_controller.dart';
import '../../application/mask_email.dart';
import 'auth_failure_banner.dart';
import 'code_focus.dart';
import 'resend_countdown.dart';
import 'verify_email_form.dart';

/// The digits a clipboard text carries, or null when fewer than six.
String? codeFromClipboard(String? text) {
  final digits = (text ?? '').replaceAll(RegExp(r'\D'), '');
  return digits.length < codeLength ? null : digits.substring(0, codeLength);
}

/// Sign-up step 4 (`design/13` §4.4): the masked email, the code field, the
/// newly chosen password, Paste, Open email app, the 60 s resend cooldown
/// and "Start over". A complete code moves on to the password; only the
/// pinned button submits, always with the selected [handle] or, after
/// `handle_taken`, the replacement (ADR-051). A wrong code shakes, buzzes,
/// clears and refocuses the field. [onVerified] gets the handle and password
/// that were accepted.
class SignUpCodeStep extends ConsumerStatefulWidget {
  const SignUpCodeStep({
    super.key,
    required this.email,
    required this.handle,
    required this.onVerified,
    required this.onStartOver,
    required this.releaseMode,
    this.leading,
  });

  final String email;

  /// The handle picked in step 1.
  final String handle;
  final void Function(String handle, String password) onVerified;
  final VoidCallback onStartOver;
  final bool releaseMode;

  /// The app bar's back button.
  final Widget? leading;

  @override
  ConsumerState<SignUpCodeStep> createState() => _SignUpCodeStepState();
}

class _SignUpCodeStepState extends ConsumerState<SignUpCodeStep>
    with ResendCountdown, VerifyEmailForm {
  @override
  void initState() {
    super.initState();
    startResendCountdown(widget.email);
  }

  Future<void> _submit() => submitVerification(
    email: widget.email,
    handle: widget.handle,
    onVerified: (handle, password) =>
        widget.onVerified(handle ?? widget.handle, password),
  );

  Future<void> _resend() => resendCode(widget.email);

  /// Reads the clipboard only on tap (`design/13` §4.4).
  Future<void> _paste() async {
    final l10n = AppLocalizations.of(context);
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    if (!mounted) return;
    final code = codeFromClipboard(data?.text);
    if (code == null) {
      RelaySnackbar.show(context, message: l10n.codePasteNone);
      return;
    }
    codeText.text = code;
    // Also when a complete code was replaced, which completes nothing.
    focusPassword();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final entry = ref.watch(
      codeEntryControllerProvider(VerifyEmailForm.purpose),
    );
    final failure = entry.failure;
    final wrongCode = failure?.code == RelayErrorCode.invalidCode;
    final mailApp = ref.watch(mailAppAvailableProvider).value ?? false;
    final idle = !entry.busy && !entry.resending;
    return RelayScaffold(
      leading: widget.leading,
      bottomBar: RelayButton(
        label: l10n.actionVerifyEmailSetPassword,
        size: RelayButtonSize.large,
        expand: true,
        loading: entry.busy,
        onPressed: formReady && !entry.resending ? _submit : null,
      ),
      child: AutofillGroup(
        // A password that was not accepted is never offered for saving.
        onDisposeAction: AutofillContextAction.cancel,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const Center(
              child: RelayIllustration(
                kind: RelayIllustrationKind.inbox,
                size: RelaySize.illustrationCompact,
              ),
            ),
            RelayStepHeader(
              title: l10n.codeTitle,
              body: l10n.codeBody(maskEmail(widget.email)),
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
            if (asksHandle) ...[
              ReplacementHandleField(
                controller: handleText,
                focusNode: handleFocus,
                enabled: !entry.busy,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            CodeFocus(
              node: codeFocus,
              child: RelayCodeField(
                controller: codeText,
                onCompleted: (_) => focusPassword(),
                enabled: idle,
                error: wrongCode ? l10n.errorInvalidCode : null,
                semanticsLabel: l10n.codeFieldLabel,
              ),
            ),
            if (wrongCode)
              ResendCodeButton(
                secondsLeft: resendSecondsFor(widget.email),
                label: l10n.actionSendNewCode,
                loading: entry.resending,
                onPressed: entry.busy ? null : _resend,
              ),
            const SizedBox(height: RelaySpacing.lg),
            ChoosePasswordFields(
              controller: passwordText,
              focusNode: passwordFocus,
              enabled: !entry.busy,
            ),
            const SizedBox(height: RelaySpacing.lg),
            Wrap(
              alignment: WrapAlignment.center,
              spacing: RelaySpacing.sm,
              runSpacing: RelaySpacing.sm,
              children: [
                RelayButton(
                  label: l10n.actionPaste,
                  icon: Icons.content_paste_rounded,
                  variant: RelayButtonVariant.tonal,
                  onPressed: idle ? _paste : null,
                ),
                if (mailApp)
                  RelayButton(
                    label: l10n.actionOpenEmail,
                    icon: Icons.mail_rounded,
                    variant: RelayButtonVariant.tonal,
                    onPressed: () => ref.read(openMailAppProvider)(),
                  ),
              ],
            ),
            const SizedBox(height: RelaySpacing.lg),
            if (!wrongCode)
              ResendCodeButton(
                secondsLeft: resendSecondsFor(widget.email),
                label: l10n.actionResendCode,
                loading: entry.resending,
                onPressed: entry.busy ? null : _resend,
              ),
            Center(
              child: RelayButton(
                label: l10n.actionStartOver,
                variant: RelayButtonVariant.text,
                onPressed: entry.busy ? null : widget.onStartOver,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
