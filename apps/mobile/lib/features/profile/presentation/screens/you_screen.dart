import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/theme/look_controller.dart';
import '../../../../core/ui/theme/look_text.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/profile_controller.dart';
import '../../application/profile_state.dart';
import '../widgets/account_hero.dart';

/// The "me" hub: the account hero, Look, Devices, Settings and, apart from
/// them, sign out (`design/15` §1). The rows stay usable while the header loads or fails, and
/// the header keeps the saved details when the server can't be asked.
/// [onSignOut] is injected by the router because sign-out belongs to the auth
/// feature (UIA-010); the guard then moves to Welcome.
class YouScreen extends ConsumerWidget {
  const YouScreen({
    super.key,
    this.onSignOut,
    this.topBanner,
    this.tasteEnabled = false,
    this.savedMessagesAvailable = true,
  });

  final VoidCallback? onSignOut;
  final Widget? topBanner;
  final bool tasteEnabled;
  final bool savedMessagesAvailable;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final profile = ref.watch(profileControllerProvider);
    final look = ref.watch(lookControllerProvider).look;
    final onSignOut = this.onSignOut;
    return RelayScaffold(
      title: l10n.youTitle,
      scrollBehindBottom: tasteEnabled,
      topBanner: topBanner,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ...switch (profile) {
            ProfileLoading() => [AccountHeroLoading(label: l10n.homeLoading)],
            ProfileFresh(:final me) ||
            ProfileRefreshing(
              :final me,
              lastFailure: null,
            ) => [AccountHero(handle: me.handle, email: me.email)],
            // One case, so a retry keeps the same note on screen: the rows
            // don't move and a screen reader has nothing to announce again.
            ProfileRefreshFailed(:final me, :final failure) ||
            ProfileRefreshing(:final me, lastFailure: final failure?) => [
              AccountHero(handle: me.handle, email: me.email),
              const SizedBox(height: RelaySpacing.lg),
              _FailureBanner(
                message: failure.code == RelayErrorCode.network
                    ? l10n.youOfflineSaved
                    : l10n.youUpdateFailedSaved,
                kind: RelayBannerKind.info,
                failure: failure,
                retrying: profile is ProfileRefreshing,
              ),
            ],
            ProfileUnavailable(:final failure) => [
              _FailureBanner(
                message: relayFailureText(l10n, failure),
                kind: RelayBannerKind.error,
                failure: failure,
              ),
            ],
          },
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [
              if (savedMessagesAvailable)
                RelaySettingsRow(
                  icon: Icons.bookmark_rounded,
                  title: l10n.savedMessagesTitle,
                  chevron: true,
                  onTap: () => pushOnce(context, AppRoutes.savedMessagesName),
                ),
              RelaySettingsRow(
                icon: Icons.palette_rounded,
                title: l10n.lookTitle,
                subtitle: lookName(l10n, look),
                chevron: true,
                onTap: () => pushOnce(context, AppRoutes.lookName),
              ),
              RelaySettingsRow(
                icon: Icons.devices_rounded,
                title: l10n.devicesTitle,
                subtitle: l10n.youDevicesSubtitle,
                chevron: true,
                onTap: () => pushOnce(context, AppRoutes.devicesName),
              ),
              RelaySettingsRow(
                icon: Icons.settings_rounded,
                title: l10n.settingsTitle,
                subtitle: l10n.youSettingsSubtitle,
                chevron: true,
                onTap: () => pushOnce(context, AppRoutes.settingsName),
              ),
            ],
          ),
          if (onSignOut != null) ...[
            const SizedBox(height: RelaySpacing.xl),
            RelayButton(
              label: l10n.actionSignOut,
              icon: Icons.logout_rounded,
              variant: RelayButtonVariant.outlined,
              expand: true,
              onPressed: () => _confirmSignOut(context, l10n, onSignOut),
            ),
          ],
        ],
      ),
    );
  }

  Future<void> _confirmSignOut(
    BuildContext context,
    AppLocalizations l10n,
    VoidCallback onSignOut,
  ) async {
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.signOutTitle,
      body: l10n.signOutBody,
      confirmLabel: l10n.actionSignOut,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (confirmed) onSignOut();
  }
}

/// Why the details could not be updated, with Retry when asking again could
/// help (UID-017). While [retrying], Retry stays in place but is disabled.
class _FailureBanner extends ConsumerWidget {
  const _FailureBanner({
    required this.message,
    required this.kind,
    required this.failure,
    this.retrying = false,
  });

  final String message;
  final RelayBannerKind kind;
  final RelayFailure failure;
  final bool retrying;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    return RelayBanner(
      message: message,
      kind: kind,
      actionLabel: relayFailureRetryable(failure)
          ? AppLocalizations.of(context).actionRetry
          : null,
      actionEnabled: !retrying,
      onAction: () => ref.read(profileControllerProvider.notifier).retry(),
    );
  }
}
