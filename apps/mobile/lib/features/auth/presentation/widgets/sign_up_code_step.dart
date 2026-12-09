import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_code_field.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_providers.dart';
import '../../application/code_entry_controller.dart';
import '../../application/mask_email.dart';
import 'code_focus.dart';
import 'resend_countdown.dart';
import 'server_sheet.dart';

/// How many digits a code has (ADR-031).
const int codeLength = 6;

/// The digits a clipboard text carries, or null when fewer than six.
String? codeFromClipboard(String? text) {
  final digits = (text ?? '').replaceAll(RegExp(r'\D'), '');
  return digits.length < codeLength ? null : digits.substring(0, codeLength);
}

/// Sign-up step 4 (`design/13` §4.4): the masked email, the code field that
/// submits on its sixth digit, Paste, Open email app, the 60 s resend
/// cooldown and "Start over". A wrong code shakes, buzzes, clears and
/// refocuses the field. [onVerified] runs once the code is accepted.
class SignUpCodeStep extends ConsumerStatefulWidget {
  const SignUpCodeStep({
    super.key,
    required this.email,
    required this.onVerified,
    required this.onStartOver,
    required this.releaseMode,
  });

  final String email;
  final VoidCallback onVerified;
  final VoidCallback onStartOver;
  final bool releaseMode;

  @override
  ConsumerState<SignUpCodeStep> createState() => _SignUpCodeStepState();
}

class _SignUpCodeStepState extends ConsumerState<SignUpCodeStep>
    with ResendCountdown {
  static const _purpose = CodePurpose.verifyEmail;

  final _code = TextEditingController();
  final _codeFocus = FocusNode(debugLabel: 'sign-up code');

  @override
  void initState() {
    super.initState();
    _code.addListener(_onCode);
    startResendCountdown();
  }

  @override
  void dispose() {
    _code
      ..removeListener(_onCode)
      ..dispose();
    _codeFocus.dispose();
    super.dispose();
  }

  void _onCode() => setState(() {});

  CodeEntryController get _controller =>
      ref.read(codeEntryControllerProvider(_purpose).notifier);

  Future<void> _verify(String code) async {
    if (code.length < codeLength) return;
    final ok = await _controller.verify(widget.email, code);
    if (!mounted) return;
    if (ok) {
      widget.onVerified();
      return;
    }
    final failure = ref.read(codeEntryControllerProvider(_purpose)).failure;
    if (failure?.code == RelayErrorCode.invalidCode) {
      // RelayCodeField shakes; the haptic is the screen's job (design/10 §11).
      RelayHaptics.error();
      _code.clear();
    }
    CodeFocus.refocus(_codeFocus);
  }

  Future<void> _resend() async {
    final l10n = AppLocalizations.of(context);
    final ok = await _controller.resend(widget.email);
    if (!mounted || !ok) return;
    startResendCountdown();
    RelaySnackbar.show(context, message: l10n.codeResent);
  }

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
    // Filling the sixth digit submits through RelayCodeField.onCompleted.
    _code.text = code;
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final entry = ref.watch(codeEntryControllerProvider(_purpose));
    final failure = entry.failure;
    final wrongCode = failure?.code == RelayErrorCode.invalidCode;
    final mailApp = ref.watch(mailAppAvailableProvider).value ?? false;
    final address = ref.watch(savedServerUrlProvider).value;
    return Column(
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
          RelayBanner(
            message: relayFailureText(
              l10n,
              failure,
              serverAddress: address,
              context: RelayErrorContext.code,
            ),
            kind: RelayBannerKind.error,
            actionLabel: failure.code == RelayErrorCode.network
                ? l10n.actionServer
                : null,
            onAction: failure.code == RelayErrorCode.network
                ? () =>
                      showServerSheet(context, releaseMode: widget.releaseMode)
                : null,
          ),
          const SizedBox(height: RelaySpacing.lg),
        ],
        CodeFocus(
          node: _codeFocus,
          child: RelayCodeField(
            controller: _code,
            onCompleted: _verify,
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
            onPressed: _resend,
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
              onPressed: entry.busy ? null : _paste,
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
            secondsLeft: resendSecondsLeft,
            label: l10n.actionResendCode,
            loading: entry.resending,
            onPressed: _resend,
          ),
        Center(
          child: RelayButton(
            label: l10n.actionStartOver,
            variant: RelayButtonVariant.text,
            onPressed: entry.busy ? null : widget.onStartOver,
          ),
        ),
        const SizedBox(height: RelaySpacing.xl),
        RelayButton(
          label: l10n.actionVerify,
          size: RelayButtonSize.large,
          expand: true,
          loading: entry.busy,
          onPressed: _code.text.length == codeLength
              ? () => _verify(_code.text)
              : null,
        ),
      ],
    );
  }
}
