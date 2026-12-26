import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/brand/relay_mark.dart';
import '../../../../core/ui/brand/relay_wordmark.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/session_controller.dart';
import '../widgets/server_chip.dart';

/// The wordmark height on Welcome (`design/13` §2).
const double _wordmarkHeight = 28;

/// The signed-out entry point (`design/13` §2): the handoff illustration, the
/// wordmark whose mark draws in once (static under reduced motion), the two
/// ways in and the server chip. A remote sign-out shows a banner (UID-021).
/// With no usable server saved, both ways in open the Server sheet first.
class WelcomeScreen extends ConsumerWidget {
  const WelcomeScreen({super.key, this.releaseMode = kReleaseMode});

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;

  static bool _signedOutRemotely(RelayFailure? failure) =>
      switch (failure?.code) {
        RelayErrorCode.unauthorized ||
        RelayErrorCode.tokenReused ||
        RelayErrorCode.invalidToken ||
        RelayErrorCode.notSignedIn => true,
        _ => false,
      };

  Future<void> _open(BuildContext context, WidgetRef ref, String name) async {
    if (!await ensureServer(context, ref, releaseMode: releaseMode)) return;
    if (context.mounted) context.pushNamed(name);
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final signedOut = ref.watch(
      sessionControllerProvider.select(
        (session) => _signedOutRemotely(session.failure),
      ),
    );
    final accountDeleted = ref.watch(
      sessionControllerProvider.select((session) => session.accountDeleted),
    );
    final credentialsNotCleared = ref.watch(
      sessionControllerProvider.select(
        (session) => session.credentialsNotCleared,
      ),
    );
    return RelayScaffold(
      showAppBar: false,
      bottomBar: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayButton(
            label: l10n.actionCreateAccount,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: () => _open(context, ref, AppRoutes.signUpName),
          ),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionIAlreadyHaveAccount,
            variant: RelayButtonVariant.text,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: () => _open(context, ref, AppRoutes.signInName),
          ),
          const SizedBox(height: RelaySpacing.sm),
          ServerChip(releaseMode: releaseMode),
        ],
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (accountDeleted) ...[
            RelayBanner(
              message: l10n.accountDeleted,
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.xl),
          ] else if (signedOut) ...[
            RelayBanner(
              message: l10n.bannerDeviceSignedOut,
              kind: RelayBannerKind.info,
            ),
            const SizedBox(height: RelaySpacing.xl),
          ],
          if (credentialsNotCleared) ...[
            RelayBanner(
              message: l10n.bannerCredentialsNotCleared,
              kind: RelayBannerKind.warning,
            ),
            const SizedBox(height: RelaySpacing.lg),
          ],
          const Center(
            child: RelayIllustration(kind: RelayIllustrationKind.handoff),
          ),
          const SizedBox(height: RelaySpacing.xl),
          const Row(
            children: [
              RelayMark(size: _wordmarkHeight, animate: true, tight: true),
              SizedBox(width: RelaySpacing.sm),
              Flexible(
                child: RelayWordmark(height: _wordmarkHeight, withMark: false),
              ),
            ],
          ),
          const SizedBox(height: RelaySpacing.lg),
          Semantics(
            header: true,
            child: Text(l10n.welcomeTitle, style: theme.textTheme.displaySmall),
          ),
          const SizedBox(height: RelaySpacing.sm),
          Text(
            l10n.welcomeBody,
            style: theme.textTheme.bodyLarge?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}
