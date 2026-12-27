import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/theme/look_controller.dart';
import '../../../../core/ui/theme/look_text.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/profile_controller.dart';
import '../../application/profile_state.dart';

/// The "me" hub: the account header, Devices, Settings and sign out
/// (`design/15` §1). The rows stay usable while the header loads or fails, and
/// the header keeps the saved details when the server can't be asked.
/// [onSignOut] is injected by the router because sign-out belongs to the auth
/// feature (UIA-010); the guard then moves to Welcome.
class YouScreen extends ConsumerWidget {
  const YouScreen({
    super.key,
    this.onSignOut,
    this.topBanner,
    this.tasteEnabled = false,
  });

  final VoidCallback? onSignOut;
  final Widget? topBanner;
  final bool tasteEnabled;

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
            ProfileLoading() => [_HeaderLoading(label: l10n.homeLoading)],
            ProfileFresh(:final me) ||
            ProfileRefreshing(
              :final me,
              lastFailure: null,
            ) => [_Header(handle: me.handle, email: me.email)],
            // One case, so a retry keeps the same note on screen: the rows
            // don't move and a screen reader has nothing to announce again.
            ProfileRefreshFailed(:final me, :final failure) ||
            ProfileRefreshing(:final me, lastFailure: final failure?) => [
              _Header(handle: me.handle, email: me.email),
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
              RelaySettingsRow(
                icon: Icons.palette_rounded,
                title: l10n.lookTitle,
                subtitle: lookName(l10n, look),
                chevron: true,
                onTap: () => context.pushNamed(AppRoutes.lookName),
              ),
              RelaySettingsRow(
                icon: Icons.devices_rounded,
                title: l10n.devicesTitle,
                subtitle: l10n.youDevicesSubtitle,
                chevron: true,
                onTap: () => context.pushNamed(AppRoutes.devicesName),
              ),
              RelaySettingsRow(
                icon: Icons.settings_rounded,
                title: l10n.settingsTitle,
                subtitle: l10n.youSettingsSubtitle,
                chevron: true,
                onTap: () => context.pushNamed(AppRoutes.settingsName),
              ),
            ],
          ),
          if (onSignOut != null) ...[
            const SizedBox(height: RelaySpacing.lg),
            RelaySection(
              children: [
                RelaySettingsRow(
                  icon: Icons.logout_rounded,
                  title: l10n.actionSignOut,
                  destructive: true,
                  onTap: () => _confirmSignOut(context, l10n, onSignOut),
                ),
              ],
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

/// The header while `/v1/me` loads: a hero-sized placeholder circle and the
/// compact loading label (`design/15` §1).
class _HeaderLoading extends StatelessWidget {
  const _HeaderLoading({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        ExcludeSemantics(
          child: SizedBox.square(
            dimension: RelayAvatarSize.hero,
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: Theme.of(context).colorScheme.surfaceContainerHighest,
                shape: BoxShape.circle,
              ),
            ),
          ),
        ),
        const SizedBox(height: RelaySpacing.md),
        RelayLoadingView(label: label, compact: true),
      ],
    );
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

class _Header extends StatelessWidget {
  const _Header({required this.handle, required this.email});

  final String handle;
  final String email;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      children: [
        RelayAvatar(handle: handle, size: RelayAvatarSize.hero),
        const SizedBox(height: RelaySpacing.md),
        Text(
          '@$handle',
          style: theme.textTheme.headlineMedium,
          textAlign: TextAlign.center,
        ),
        const SizedBox(height: RelaySpacing.xs),
        Text(
          email,
          style: theme.textTheme.bodyMedium?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
          textAlign: TextAlign.center,
        ),
      ],
    );
  }
}
