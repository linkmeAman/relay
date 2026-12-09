import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_header.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/validation/relay_validators.dart';
import '../../application/session_controller.dart';
import '../../application/verify_email_controller.dart';
import '../widgets/auth_navigation.dart';

class VerifyEmailScreen extends ConsumerStatefulWidget {
  const VerifyEmailScreen({super.key, this.email});

  /// Prefills the email field from `/verify-email?email=` (`design/12` §2).
  final String? email;

  @override
  ConsumerState<VerifyEmailScreen> createState() => _VerifyEmailScreenState();
}

class _VerifyEmailScreenState extends ConsumerState<VerifyEmailScreen> {
  final _token = TextEditingController();
  final _email = TextEditingController();
  bool _submitted = false;
  RelayFieldError? _tokenError;
  RelayFieldError? _emailError;

  /// The saved address a transport failure names, loaded on open.
  String _serverUrl = SessionController.defaultServerUrl;

  @override
  void initState() {
    super.initState();
    _email.text = widget.email ?? '';
    _loadServerUrl();
  }

  Future<void> _loadServerUrl() async {
    final url = await ref
        .read(sessionControllerProvider.notifier)
        .savedServerUrl();
    if (!mounted) return;
    setState(() => _serverUrl = url);
  }

  @override
  void dispose() {
    _token.dispose();
    _email.dispose();
    super.dispose();
  }

  void _validate() {
    setState(() {
      _emailError = _email.text.trim().contains('@')
          ? null
          : RelayFieldError.emailFormat;
      _tokenError = _token.text.trim().length == 6
          ? null
          : RelayFieldError.required;
    });
  }

  Future<void> _submit() async {
    setState(() => _submitted = true);
    _validate();
    if (_tokenError != null || _emailError != null) return;
    await ref
        .read(verifyEmailControllerProvider.notifier)
        .verify(_email.text.trim(), _token.text.trim());
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final submit = ref.watch(verifyEmailControllerProvider);
    final busy = submit.busy;
    final failure = submit.failure;
    final tokenError = _submitted ? _tokenError : null;
    final emailError = _submitted ? _emailError : null;
    if (submit.success) {
      return RelayScaffold(
        title: l10n.verifyEmailTitle,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            RelayBanner(
              message: l10n.verifyEmailDone,
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.lg),
            RelayButton(
              label: l10n.actionBackToSignIn,
              onPressed: () => backToSignIn(context),
            ),
          ],
        ),
      );
    }
    return RelayScaffold(
      title: l10n.verifyEmailTitle,
      showAppBar: false,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayHeader(appName: l10n.appTitle, title: l10n.verifyEmailTitle),
          const SizedBox(height: RelaySpacing.xl),
          RelayBanner(
            message: l10n.verifyEmailHint,
            kind: RelayBannerKind.info,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldEmail,
            controller: _email,
            error: emailError == null ? null : l10n.validationEmailInvalid,
            keyboardType: TextInputType.emailAddress,
            autofillHints: const [AutofillHints.email],
            textInputAction: TextInputAction.next,
            enabled: !busy,
            onChanged: _submitted ? (_) => _validate() : null,
          ),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldVerificationCode,
            controller: _token,
            error: tokenError == null ? null : l10n.validationRequired,
            textInputAction: TextInputAction.done,
            enabled: !busy,
            onChanged: _submitted
                ? (_) {
                    _validate();
                  }
                : null,
            onSubmitted: (_) => _submit(),
          ),
          if (failure != null) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: relayFailureText(
                l10n,
                failure,
                serverAddress: _serverUrl,
              ),
              kind: RelayBannerKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionVerify,
            loading: busy,
            onPressed: _submit,
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionBackToSignIn,
            variant: RelayButtonVariant.text,
            onPressed: busy ? null : () => backToSignIn(context),
          ),
        ],
      ),
    );
  }
}
