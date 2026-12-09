import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/session_controller.dart';

/// The signed-out entry point (`design/13` §2), kept minimal until P3: the
/// title, the two ways in and the session failure (for example a remote
/// sign-out, UID-021).
class WelcomeScreen extends ConsumerWidget {
  const WelcomeScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final failure = ref.watch(
      sessionControllerProvider.select((session) => session.failure),
    );
    return RelayScaffold(
      title: l10n.welcomeTitle,
      bottomBar: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayButton(
            label: l10n.actionCreateAccount,
            onPressed: () => context.pushNamed(AppRoutes.signUpName),
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionIAlreadyHaveAccount,
            variant: RelayButtonVariant.text,
            onPressed: () => context.pushNamed(AppRoutes.signInName),
          ),
        ],
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (failure != null) ...[
            RelayBanner(
              message: relayFailureText(l10n, failure),
              kind: RelayBannerKind.info,
            ),
            const SizedBox(height: RelaySpacing.lg),
          ],
          Text(l10n.welcomeBody, style: Theme.of(context).textTheme.bodyLarge),
        ],
      ),
    );
  }
}
