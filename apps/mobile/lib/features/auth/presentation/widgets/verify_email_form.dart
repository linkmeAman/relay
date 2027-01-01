import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/code_entry_controller.dart';
import 'code_focus.dart';
import 'handle_input_formatter.dart';
import 'password_rule.dart';
import 'resend_countdown.dart';

/// How many digits a code has (ADR-031).
const int codeLength = 6;

/// What both email verification screens share (`design/13` §4.4, §6,
/// ADR-051): the code, the newly chosen password and, after `handle_taken`,
/// another handle, all sent together by one explicit button.
///
/// The code and the password live only in these text controllers (UID-034,
/// SEC-001). They are cleared once the email is verified and on dispose,
/// which is also how cancelling clears them.
mixin VerifyEmailForm<W extends ConsumerStatefulWidget>
    on ConsumerState<W>, ResendCountdown<W> {
  static const CodePurpose purpose = CodePurpose.verifyEmail;

  final codeText = TextEditingController();
  final passwordText = TextEditingController();
  final handleText = TextEditingController();
  final codeFocus = FocusNode(debugLabel: 'verify code');
  final passwordFocus = FocusNode(debugLabel: 'verify password');
  final handleFocus = FocusNode(debugLabel: 'verify handle');

  late final List<TextEditingController> _texts = [
    codeText,
    passwordText,
    handleText,
  ];
  String? _conflictEmail;

  /// Whether the server refused the handle, so another one must be entered.
  /// A new code for the same email does not free the refused handle.
  bool asksHandle(String email) => emailKey(email) == _conflictEmail;

  /// Whether every field may be sent.
  bool formReady(String email) =>
      codeText.text.length == codeLength &&
      AuthFieldRules.passwordLength(passwordText.text) == PasswordLength.ok &&
      (!asksHandle(email) || AuthFieldRules.isHandle(handleText.text));

  CodeEntryController get _controller =>
      ref.read(codeEntryControllerProvider(purpose).notifier);

  @override
  void initState() {
    super.initState();
    for (final text in _texts) {
      text.addListener(_rebuild);
    }
  }

  @override
  void dispose() {
    for (final text in _texts) {
      text
        ..removeListener(_rebuild)
        ..clear()
        ..dispose();
    }
    codeFocus.dispose();
    passwordFocus.dispose();
    handleFocus.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  /// A complete code moves on to the password and never submits (ADR-051).
  void focusPassword() => passwordFocus.requestFocus();

  /// Sends the code and the password for [email], with the replacement
  /// handle once one was asked for and [handle] before that. [onVerified]
  /// gets exactly the handle and password that were sent, after the fields
  /// are cleared.
  Future<void> submitVerification({
    required String email,
    String? handle,
    required void Function(String? handle, String password) onVerified,
  }) async {
    if (!formReady(email)) return;
    final sentHandle = asksHandle(email) ? handleText.text : handle;
    final sentPassword = passwordText.text;
    final ok = await _controller.verify(
      email,
      codeText.text,
      newPassword: sentPassword,
      handle: sentHandle,
    );
    if (!mounted) return;
    if (ok) {
      // Only an accepted password may be offered to the password manager.
      TextInput.finishAutofillContext();
      codeText.clear();
      passwordText.clear();
      onVerified(sentHandle, sentPassword);
      return;
    }
    switch (ref.read(codeEntryControllerProvider(purpose)).failure?.code) {
      case RelayErrorCode.invalidCode:
        // RelayCodeField shakes; the haptic is the screen's job (design/10
        // §11). The password stays, only the code is spent.
        RelayHaptics.error();
        codeText.clear();
        CodeFocus.refocus(codeFocus);
      case RelayErrorCode.handleTaken:
        // The code still works: everything stays for the retry.
        if (!asksHandle(email)) handleText.clear();
        setState(() {
          _conflictEmail = emailKey(email);
        });
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted) handleFocus.requestFocus();
        });
      default:
        break;
    }
  }

  /// Sends a new code to [email]; true when the server took the request. It
  /// replaces the old code, which is dropped, but never one entered while
  /// the request ran.
  Future<bool> resendCode(String email) async {
    final l10n = AppLocalizations.of(context);
    final oldCode = codeText.text;
    final ok = await _controller.resend(email);
    if (!mounted || !ok) return false;
    if (codeText.text == oldCode) codeText.clear();
    startResendCountdown(email);
    RelaySnackbar.show(context, message: l10n.codeResent);
    return true;
  }
}

/// Asks for another handle after `handle_taken`; the banner above it says
/// why (`design/13` §4.4).
class ReplacementHandleField extends StatelessWidget {
  const ReplacementHandleField({
    super.key,
    required this.controller,
    required this.focusNode,
    required this.enabled,
  });

  final TextEditingController controller;
  final FocusNode focusNode;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayTextField(
      label: l10n.fieldUsername,
      controller: controller,
      exactText: true,
      focusNode: focusNode,
      prefixText: '@',
      helper: l10n.signUpHandleHelper,
      enabled: enabled,
      inputFormatters: const [HandleInputFormatter()],
      maxLength: AuthFieldRules.handleMaxLength,
      autofillHints: const [AutofillHints.newUsername],
      textInputAction: TextInputAction.done,
    );
  }
}

/// "Choose your password" next to the email code: what it is for, the field
/// with its show/hide toggle, the length rule, and that the handle is not
/// secured yet (`design/13` §4.4, ADR-051).
class ChoosePasswordFields extends StatelessWidget {
  const ChoosePasswordFields({
    super.key,
    required this.controller,
    required this.focusNode,
    required this.enabled,
  });

  final TextEditingController controller;
  final FocusNode focusNode;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final noteStyle = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final length = AuthFieldRules.passwordLength(controller.text);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(l10n.verifyPasswordNote, style: noteStyle),
        const SizedBox(height: RelaySpacing.md),
        RelayTextField(
          label: l10n.fieldChoosePassword,
          controller: controller,
          focusNode: focusNode,
          obscureText: true,
          showPasswordLabel: l10n.a11yShowPassword,
          hidePasswordLabel: l10n.a11yHidePassword,
          error: length == PasswordLength.tooLong
              ? l10n.validationPasswordTooLong
              : null,
          enabled: enabled,
          autofillHints: const [AutofillHints.newPassword],
          // Done closes the keyboard; only the button submits.
          textInputAction: TextInputAction.done,
        ),
        const SizedBox(height: RelaySpacing.sm),
        PasswordRule(met: length == PasswordLength.ok),
        const SizedBox(height: RelaySpacing.md),
        Text(l10n.verifyHandleNote, style: noteStyle),
      ],
    );
  }
}
