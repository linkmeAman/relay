import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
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
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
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
  const WelcomeScreen({
    super.key,
    this.releaseMode = kReleaseMode,
    this.guestEntry,
  });

  /// Whether `http` servers are refused; tests inject it.
  final bool releaseMode;
  final Widget? guestEntry;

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
    if (context.mounted) pushOnce(context, name);
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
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
            variant: RelayButtonVariant.outlined,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: () => _open(context, ref, AppRoutes.signInName),
          ),
          const SizedBox(height: RelaySpacing.sm),
          ServerChip(releaseMode: releaseMode),
        ],
      ),
      // The page lays itself out, to stand in the middle of the free space.
      scroll: false,
      child: LayoutBuilder(
        builder: (context, page) => SingleChildScrollView(
          padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.xl),
          child: Center(
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: RelayLayout.formWidth,
                minHeight: page.maxHeight,
              ),
              // Banners at the top, nothing at the bottom: the rest is centred
              // in the space between.
              child: Column(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      const SizedBox(height: RelaySpacing.lg),
                      if (accountDeleted)
                        RelayBanner(
                          message: l10n.accountDeleted,
                          kind: RelayBannerKind.success,
                        )
                      else if (signedOut)
                        RelayBanner(
                          message: l10n.bannerDeviceSignedOut,
                          kind: RelayBannerKind.info,
                        ),
                      if (credentialsNotCleared) ...[
                        if (accountDeleted || signedOut)
                          const SizedBox(height: RelaySpacing.lg),
                        RelayBanner(
                          message: l10n.bannerCredentialsNotCleared,
                          kind: RelayBannerKind.warning,
                        ),
                      ],
                    ],
                  ),
                  const _Introduction(),
                  ?guestEntry,
                  const SizedBox(height: RelaySpacing.lg),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The drawing, the logo, the title and the sentence, all centred.
class _Introduction extends StatelessWidget {
  const _Introduction();

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    return Column(
      children: [
        const RelayIllustration(kind: RelayIllustrationKind.handoff),
        const SizedBox(height: RelaySpacing.xl),
        const Row(
          mainAxisAlignment: MainAxisAlignment.center,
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
          child: Text(
            l10n.welcomeTitle,
            textAlign: TextAlign.center,
            style: theme.textTheme.displaySmall,
          ),
        ),
        const SizedBox(height: RelaySpacing.sm),
        Text(
          l10n.welcomeBody,
          textAlign: TextAlign.center,
          style: theme.textTheme.bodyLarge?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
      ],
    );
  }
}
