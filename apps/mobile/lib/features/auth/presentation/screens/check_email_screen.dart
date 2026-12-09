import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// Next step after creating an account (UID-023): say where the token went and
/// offer the one action that matters.
class CheckEmailScreen extends StatelessWidget {
  const CheckEmailScreen({super.key, required this.email});

  final String email;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayScaffold(
      title: l10n.checkEmailTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayBanner(
            message: l10n.checkEmailBody(email),
            kind: RelayBannerKind.success,
          ),
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionContinue,
            onPressed: () => context.pushReplacementNamed(
              AppRoutes.verifyEmailName,
              queryParameters: {AppRoutes.emailParam: email},
            ),
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionBackToSignIn,
            variant: RelayButtonVariant.text,
            onPressed: () => context.pushReplacementNamed(AppRoutes.signInName),
          ),
        ],
      ),
    );
  }
}
