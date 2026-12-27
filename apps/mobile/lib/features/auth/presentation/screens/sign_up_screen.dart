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
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/sign_up_controller.dart';
import '../widgets/auth_failure_banner.dart';
import '../widgets/auth_header.dart';
import '../widgets/auth_step_bar.dart';
import '../widgets/handle_input_formatter.dart';
import '../widgets/password_rule.dart';
import '../widgets/sign_up_code_step.dart';
import '../widgets/step_switcher.dart';

/// Sign-up (`design/13` §4): username, email and password steps, then the
/// code with the password to sign in with, then verified with an automatic
/// sign-in, all on one route. The password of step 3 is provisional: it lives
/// only in this `State` (UID-034, UID-044), is cleared as soon as the server
/// took the registration, and is never used again (ADR-051). Field errors
/// appear on blur or submit, then follow each edit.
class SignUpScreen extends ConsumerStatefulWidget {
  const SignUpScreen({super.key, this.releaseMode = kReleaseMode});

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  /// How long the verified state stays at least (`design/13` §4.5).
  static const Duration verifiedHold = Duration(milliseconds: 800);

  @override
  ConsumerState<SignUpScreen> createState() => _SignUpScreenState();
}

class _SignUpScreenState extends ConsumerState<SignUpScreen> {
  final _handle = TextEditingController();
  final _email = TextEditingController();
  final _password = TextEditingController();
  late final List<TextEditingController> _fields = [_handle, _email, _password];
  late final List<FocusNode> _focus = List.generate(3, (_) => FocusNode());

  /// Steps whose field errors are visible (after a blur or a submit).
  final Set<int> _showErrors = {};

  @override
  void initState() {
    super.initState();
    for (var i = 0; i < _focus.length; i++) {
      final step = i + 1;
      _focus[i].addListener(() {
        if (!_focus[i].hasFocus && _fields[i].text.isNotEmpty) {
          setState(() => _showErrors.add(step));
        }
      });
    }
    for (final field in _fields) {
      field.addListener(_rebuild);
    }
  }

  @override
  void dispose() {
    for (final field in _fields) {
      field.removeListener(_rebuild);
    }
    _password.clear();
    for (final field in _fields) {
      field.dispose();
    }
    for (final node in _focus) {
      node.dispose();
    }
    super.dispose();
  }

  void _rebuild() => setState(() {});

  SignUpController get _controller =>
      ref.read(signUpControllerProvider.notifier);

  /// The local error of [step], or null when its field is valid.
  String? _localError(AppLocalizations l10n, int step) => switch (step) {
    1 =>
      AuthFieldRules.isHandle(_handle.text)
          ? null
          : l10n.validationHandleInvalid,
    2 =>
      AuthFieldRules.isEmail(_email.text.trim())
          ? null
          : l10n.validationEmailInvalid,
    _ => switch (AuthFieldRules.passwordLength(_password.text)) {
      PasswordLength.tooShort => l10n.validationPasswordLength,
      PasswordLength.tooLong => l10n.validationPasswordTooLong,
      PasswordLength.ok => null,
    },
  };

  Future<void> _next() async {
    final l10n = AppLocalizations.of(context);
    final state = ref.read(signUpControllerProvider);
    if (state.busy) return;
    final step = state.step;
    if (_localError(l10n, step) != null) {
      setState(() => _showErrors.add(step));
      return;
    }
    switch (step) {
      case 1:
        _controller.submitHandle(_handle.text);
      case 2:
        _controller.submitEmail(_email.text.trim());
      default:
        final registered = await _controller.register(_password.text);
        if (registered && mounted) _password.clear();
    }
  }

  Future<void> _back() async {
    final state = ref.read(signUpControllerProvider);
    if (state.busy) return;
    switch (state.phase) {
      case SignUpPhase.form when state.step > 1:
        _controller.back();
      case SignUpPhase.form:
        await Navigator.of(context).maybePop();
      case SignUpPhase.code:
        await _verifyLater();
      case SignUpPhase.verified:
        return;
    }
  }

  Future<void> _verifyLater() async {
    final l10n = AppLocalizations.of(context);
    final leave = await RelayDialog.confirm(
      context,
      title: l10n.verifyLaterTitle,
      body: l10n.verifyLaterBody,
      confirmLabel: l10n.verifyLaterConfirm,
      cancelLabel: l10n.verifyLaterCancel,
    );
    if (!leave || !mounted) return;
    context.goNamed(AppRoutes.welcomeName);
  }

  Future<void> _startOver() async {
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.startOverTitle,
      body: l10n.startOverBody,
      confirmLabel: l10n.startOverConfirm,
      cancelLabel: l10n.actionCancel,
    );
    if (!confirmed || !mounted) return;
    for (final field in _fields) {
      field.clear();
    }
    _showErrors.clear();
    _controller.startOver();
  }

  /// Verified: hold the success state for at least 800 ms, then sign in with
  /// the [handle] and [password] the server just accepted (ADR-051). Success
  /// leaves through the guard; failure goes to Sign in with that handle and
  /// the verified banner, never the password (`design/13` §4.5).
  Future<void> _onVerified(String handle, String password) async {
    _controller.markVerified();
    RelayHaptics.success();
    // A successful sign-in leaves at once through the guard, so the hold
    // comes first.
    await Future<void>.delayed(SignUpScreen.verifiedHold);
    if (!mounted) return;
    final signedIn = await _controller.signIn(
      handle: handle,
      password: password,
    );
    if (!mounted || signedIn) return;
    context.goNamed(
      AppRoutes.signInName,
      queryParameters: {
        AppRoutes.handleParam: handle,
        AppRoutes.verifiedParam: '1',
      },
    );
  }

  Widget _field(AppLocalizations l10n, SignUpState state) {
    final step = state.step;
    final serverError =
        step == 1 &&
            state.failure?.code == RelayErrorCode.handleTaken &&
            _handle.text == state.handle
        ? relayFailureText(
            l10n,
            state.failure!,
            context: RelayErrorContext.signUp,
            handle: state.handle,
          )
        : null;
    final error =
        serverError ??
        (_showErrors.contains(step) ||
                (step == 3 &&
                    AuthFieldRules.passwordLength(_password.text) ==
                        PasswordLength.tooLong)
            ? _localError(l10n, step)
            : null);
    return switch (step) {
      1 => RelayTextField(
        label: l10n.fieldUsername,
        controller: _handle,
        exactText: true,
        focusNode: _focus[0],
        prefixText: '@',
        helper: l10n.signUpHandleHelper,
        error: error,
        autofocus: true,
        inputFormatters: const [HandleInputFormatter()],
        maxLength: AuthFieldRules.handleMaxLength,
        autofillHints: const [AutofillHints.newUsername],
        textInputAction: TextInputAction.next,
        onSubmitted: (_) => _next(),
      ),
      2 => RelayTextField(
        label: l10n.fieldEmail,
        controller: _email,
        exactText: true,
        focusNode: _focus[1],
        error: error,
        autofocus: true,
        keyboardType: TextInputType.emailAddress,
        autofillHints: const [AutofillHints.email],
        textInputAction: TextInputAction.next,
        onSubmitted: (_) => _next(),
      ),
      _ => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayTextField(
            label: l10n.fieldPassword,
            controller: _password,
            focusNode: _focus[2],
            obscureText: true,
            showPasswordLabel: l10n.a11yShowPassword,
            hidePasswordLabel: l10n.a11yHidePassword,
            error: error,
            autofocus: true,
            enabled: !state.busy,
            autofillHints: const [AutofillHints.newPassword],
            textInputAction: TextInputAction.done,
            onSubmitted: (_) => _next(),
          ),
          const SizedBox(height: RelaySpacing.sm),
          PasswordRule(
            met:
                AuthFieldRules.passwordLength(_password.text) ==
                PasswordLength.ok,
          ),
        ],
      ),
    };
  }

  Widget _form(AppLocalizations l10n, SignUpState state) {
    final step = state.step;
    final (title, body) = switch (step) {
      1 => (l10n.signUpHandleTitle, l10n.signUpHandleBody),
      2 => (l10n.signUpEmailTitle, l10n.signUpEmailBody),
      _ => (l10n.signUpPasswordTitle, l10n.signUpPasswordBody),
    };
    final failure = state.failure;
    final colors = RelaySemanticColors.of(context);
    final chats = colors.areaChats;
    final (icon, pair) = switch (step) {
      1 => (
        Icons.alternate_email_rounded,
        RelayRolePair(fill: chats.fill, on: chats.on),
      ),
      2 => (Icons.mail_outline_rounded, colors.stepNow),
      _ => (Icons.lock_outline_rounded, colors.stepDone),
    };
    return StepSwitcher(
      stepKey: ValueKey<int>(step),
      forward: state.forward,
      child: AutofillGroup(
        // The password of step 3 is provisional, so the password manager must
        // not offer to save it or fill it in later (ADR-051).
        onDisposeAction: AutofillContextAction.cancel,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AuthHeader(icon: icon, colors: pair, title: title, body: body),
            const SizedBox(height: RelaySpacing.xl),
            if (failure != null &&
                failure.code != RelayErrorCode.handleTaken) ...[
              AuthFailureBanner(
                failure: failure,
                errorContext: RelayErrorContext.signUp,
                releaseMode: widget.releaseMode,
              ),
              const SizedBox(height: RelaySpacing.lg),
            ],
            _field(l10n, state),
          ],
        ),
      ),
    );
  }

  Widget _verified(AppLocalizations l10n) {
    final theme = Theme.of(context);
    return Semantics(
      liveRegion: true,
      child: Column(
        children: [
          const SizedBox(height: RelaySpacing.xxl),
          const RelayIllustration(
            kind: RelayIllustrationKind.success,
            size: RelaySize.illustrationCompact,
          ),
          const SizedBox(height: RelaySpacing.xl),
          Text(
            l10n.verifiedTitle,
            textAlign: TextAlign.center,
            style: theme.textTheme.headlineLarge,
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(signUpControllerProvider);
    final phase = state.phase;
    final inForm = phase == SignUpPhase.form;
    final valid = inForm && _localError(l10n, state.step) == null;
    final leading = phase == SignUpPhase.verified
        ? null
        : RelayIconButton(
            icon: Icons.arrow_back_rounded,
            tooltip: MaterialLocalizations.of(context).backButtonTooltip,
            onPressed: _back,
          );
    return PopScope(
      canPop: inForm && state.step == 1,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _back();
      },
      child: switch (phase) {
        SignUpPhase.form => RelayScaffold(
          showAppBar: false,
          topBanner: AuthStepBar(
            step: state.step,
            count: SignUpState.formSteps,
            leading: leading,
          ),
          bottomBar: RelayButton(
            label: state.step == SignUpState.formSteps
                ? l10n.actionCreateAccount
                : l10n.actionNext,
            size: RelayButtonSize.large,
            expand: true,
            loading: state.busy,
            onPressed: valid ? _next : null,
          ),
          child: _form(l10n, state),
        ),
        SignUpPhase.code => SignUpCodeStep(
          email: state.email,
          handle: state.handle,
          leading: leading,
          onVerified: _onVerified,
          onStartOver: _startOver,
          releaseMode: widget.releaseMode,
        ),
        SignUpPhase.verified => RelayScaffold(child: _verified(l10n)),
      },
    );
  }
}
