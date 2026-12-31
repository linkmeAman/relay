import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/app_version.dart';
import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/theme/look_controller.dart';
import '../../../../core/ui/theme/look_text.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_typography.dart';
import '../../application/server_address.dart';
import '../../application/technical_details_controller.dart';

/// Settings (`design/15` §3): the look, blocked people, the read-only server,
/// the version, licenses and technical ids, and last, deleting the account. [serverUrl] is injected by the router
/// because the session belongs to the auth feature (UIA-010).
class SettingsScreen extends ConsumerWidget {
  const SettingsScreen({super.key, this.serverUrl, this.topBanner});

  final String? serverUrl;
  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final look = ref.watch(lookControllerProvider).look;
    return RelayScaffold(
      title: l10n.settingsTitle,
      topBanner: topBanner,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: RelaySpacing.sm,
        children: [
          RelaySection(
            children: [
              RelaySettingsRow(
                icon: Icons.palette_rounded,
                title: l10n.lookTitle,
                subtitle: lookName(l10n, look),
                trailing: const _LookColours(),
                onTap: () => pushOnce(context, AppRoutes.lookName),
              ),
            ],
          ),
          RelaySection(
            title: l10n.settingsPrivacySection,
            children: [
              RelaySettingsRow(
                icon: Icons.block_rounded,
                title: l10n.blockedPeopleTitle,
                chevron: true,
                onTap: () => pushOnce(context, AppRoutes.blockedPeopleName),
              ),
            ],
          ),
          RelaySection(
            title: l10n.settingsServerSection,
            children: [
              RelaySettingsRow(
                icon: Icons.dns_rounded,
                title:
                    serverAddressLabel(serverUrl) ?? l10n.settingsServerUnknown,
                subtitle: l10n.settingsServerLocked,
                trailing: Icon(
                  Icons.lock_outline_rounded,
                  size: RelaySize.icon,
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
              ),
            ],
          ),
          RelaySection(
            title: l10n.settingsAboutSection,
            children: [
              RelaySettingsRow(
                icon: Icons.info_outline_rounded,
                title: l10n.settingsVersion(appVersion),
              ),
              RelaySettingsRow(
                icon: Icons.description_rounded,
                title: l10n.licensesTitle,
                chevron: true,
                onTap: () => pushOnce(context, AppRoutes.licensesName),
              ),
              const _TechnicalDetails(),
            ],
          ),
          RelaySection(
            title: l10n.settingsAccountSection,
            children: [
              RelaySettingsRow(
                icon: Icons.delete_rounded,
                title: l10n.deleteAccountTitle,
                destructive: true,
                chevron: true,
                onTap: () => pushOnce(context, AppRoutes.deleteAccountName),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// The end of the Look row: a taste of the look in use, next to its name, and
/// the usual arrow.
class _LookColours extends StatelessWidget {
  const _LookColours();

  @override
  Widget build(BuildContext context) {
    final art = RelaySemanticColors.of(context).art;
    return Row(
      mainAxisSize: MainAxisSize.min,
      spacing: RelaySpacing.xs,
      children: [
        for (final color in [art.fill1, art.fill2, art.fill3])
          SizedBox.square(
            dimension: RelaySpacing.md,
            child: DecoratedBox(
              decoration: BoxDecoration(color: color, shape: BoxShape.circle),
            ),
          ),
        Icon(
          Icons.chevron_right_rounded,
          size: RelaySize.icon,
          color: Theme.of(context).colorScheme.onSurfaceVariant,
        ),
      ],
    );
  }
}

/// The expandable technical ids. Expansion is widget-local state (UID-034);
/// the ids load only once the row is opened. Ids are not secrets, and tokens
/// are never part of them.
class _TechnicalDetails extends StatefulWidget {
  const _TechnicalDetails();

  @override
  State<_TechnicalDetails> createState() => _TechnicalDetailsState();
}

class _TechnicalDetailsState extends State<_TechnicalDetails> {
  bool _expanded = false;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final duration = RelayMotion.of(context, RelayMotion.short);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Semantics(
          expanded: _expanded,
          child: RelaySettingsRow(
            icon: Icons.code_rounded,
            title: l10n.homeTechnicalDetails,
            trailing: AnimatedRotation(
              turns: _expanded ? 0.5 : 0,
              duration: duration,
              child: Icon(
                Icons.expand_more_rounded,
                size: RelaySize.icon,
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
            onTap: () => setState(() => _expanded = !_expanded),
          ),
        ),
        AnimatedSize(
          duration: duration,
          curve: RelayMotion.standard,
          alignment: AlignmentDirectional.topStart,
          child: _expanded
              ? const Padding(
                  padding: EdgeInsetsDirectional.only(
                    start: RelaySpacing.lg,
                    end: RelaySpacing.lg,
                    bottom: RelaySpacing.md,
                  ),
                  child: _TechnicalIds(),
                )
              : const SizedBox(width: double.infinity),
        ),
      ],
    );
  }
}

class _TechnicalIds extends ConsumerWidget {
  const _TechnicalIds();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return ref
        .watch(technicalDetailsControllerProvider)
        .when(
          loading: () =>
              RelayLoadingView(label: l10n.homeLoading, compact: true),
          error: (error, stackTrace) => RelayBanner(
            message: relayFailureText(
              l10n,
              error is RelayFailure
                  ? error
                  : const RelayFailure(RelayErrorCode.internal),
            ),
            kind: RelayBannerKind.error,
            actionLabel: relayFailureRetryable(error) ? l10n.actionRetry : null,
            onAction: () => ref.invalidate(technicalDetailsControllerProvider),
          ),
          data: (details) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _IdentityRow(label: l10n.homeLabelUser, value: details.userId),
              _IdentityRow(
                label: l10n.homeLabelDevice,
                value: details.deviceId,
              ),
              _IdentityRow(
                label: l10n.homeLabelSession,
                value: details.sessionId,
              ),
            ],
          ),
        );
  }
}

/// One id: its label above, the value selectable in tabular figures, so it
/// wraps cleanly at any text size.
class _IdentityRow extends StatelessWidget {
  const _IdentityRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.xs),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            style: theme.textTheme.labelLarge?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          SelectableText(
            value,
            style: theme.textTheme.bodyMedium?.copyWith(
              fontFeatures: RelayTypography.tabular,
            ),
          ),
        ],
      ),
    );
  }
}
