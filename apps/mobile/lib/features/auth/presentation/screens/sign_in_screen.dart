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
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/auth_field_rules.dart';
import '../../application/session_controller.dart';
import '../widgets/auth_failure_banner.dart';
import '../widgets/auth_header.dart';
import '../widgets/handle_input_formatter.dart';
import '../widgets/server_chip.dart';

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
    this.guestEntry,
  });

  final Widget? guestEntry;

  final String? handle;
  final bool verified;

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  @override
  ConsumerState<SignInScreen> createState() => _SignInScreenState();
}

class _SignInScreenState extends ConsumerState<SignInScreen>
    with WidgetsBindingObserver {
  final _passwordAndForgot = GlobalKey();

  /// Keeps "Create account" itself when it moves between bar and form.
  final _createAccount = GlobalKey();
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
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _passwordFocus.addListener(_showForgot);
  }

  @override
  void didChangeMetrics() => _showForgot();

  void _showForgot() {
    if (!_passwordFocus.hasFocus) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final target = _passwordAndForgot.currentContext;
      if (mounted && _passwordFocus.hasFocus && target != null) {
        Scrollable.ensureVisible(target, alignment: 1);
      }
    });
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _passwordFocus.removeListener(_showForgot);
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
    if (_handleError(l10n) != null || _passwordError(l10n) != null) {
      // The new error row pushes "Forgot password?" down.
      _showForgot();
      return;
    }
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

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final session = ref.watch(sessionControllerProvider);
    final busy = _submitting || session.busy;
    final failure = busy
        ? null
        : (_localFailure ?? (_attempted ? session.failure : null));
    final scheme = Theme.of(context).colorScheme;
    // Only where the whole button fits over the keyboard, also at 200% text.
    final createInBar =
        MediaQuery.sizeOf(context).height -
            MediaQuery.viewInsetsOf(context).bottom >=
        RelayLayout.compactHeight;
    final createAccount = RelayButton(
      key: _createAccount,
      label: l10n.signInCreateAccount,
      variant: RelayButtonVariant.text,
      expand: true,
      onPressed: busy
          ? null
          : () => context.pushReplacementNamed(AppRoutes.signUpName),
    );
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
          if (createInBar) ...[
            const SizedBox(height: RelaySpacing.xs),
            createAccount,
          ],
        ],
      ),
      child: AutofillGroup(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AuthHeader(
              icon: Icons.waving_hand_rounded,
              colors: RelayRolePair(fill: scheme.primary, on: scheme.onPrimary),
              title: l10n.signInTitle,
              body: l10n.signInBody,
            ),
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
              AuthFailureBanner(
                failure: failure,
                errorContext: RelayErrorContext.signIn,
                releaseMode: widget.releaseMode,
              ),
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
            Column(
              key: _passwordAndForgot,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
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
                        : () => pushOnce(context, AppRoutes.forgotPasswordName),
                  ),
                ),
              ],
            ),
            if (!createInBar) createAccount,
            // Always offered; that screen also sends a new code (design/13 §5).
            RelayButton(
              label: l10n.signInEnterCode,
              variant: RelayButtonVariant.text,
              expand: true,
              onPressed: busy
                  ? null
                  : () => pushOnce(context, AppRoutes.verifyEmailName),
            ),
            ServerChip(releaseMode: widget.releaseMode, enabled: !busy),
            ?widget.guestEntry,
          ],
        ),
      ),
    );
  }
}
