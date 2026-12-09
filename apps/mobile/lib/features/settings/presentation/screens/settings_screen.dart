import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/technical_details_controller.dart';

/// Settings (`design/15` §3): the read-only server, licenses and the
/// technical ids. [serverUrl] is injected by the router because the session
/// belongs to the auth feature (UIA-010). P5 brings the final layout.
class SettingsScreen extends StatelessWidget {
  const SettingsScreen({super.key, this.serverUrl});

  final String? serverUrl;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final serverUrl = this.serverUrl;
    return RelayScaffold(
      title: l10n.settingsTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelaySection(
            title: l10n.fieldServerAddress,
            children: [
              RelaySettingsRow(
                icon: Icons.dns_rounded,
                title: serverUrl == null || serverUrl.isEmpty
                    ? l10n.settingsServerUnknown
                    : serverUrl,
                subtitle: l10n.settingsServerLocked,
              ),
            ],
          ),
          const SizedBox(height: RelaySpacing.lg),
          RelaySection(
            children: [
              RelaySettingsRow(
                icon: Icons.description_rounded,
                title: l10n.licensesTitle,
                chevron: true,
                onTap: () => context.pushNamed(AppRoutes.licensesName),
              ),
              const _TechnicalDetails(),
            ],
          ),
        ],
      ),
    );
  }
}

class _TechnicalDetails extends ConsumerWidget {
  const _TechnicalDetails();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return ExpansionTile(
      leading: const Icon(Icons.code_rounded),
      title: Text(l10n.homeTechnicalDetails),
      childrenPadding: const EdgeInsets.symmetric(
        horizontal: RelaySpacing.lg,
        vertical: RelaySpacing.sm,
      ),
      children: [
        ref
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
                actionLabel: relayFailureRetryable(error)
                    ? l10n.actionRetry
                    : null,
                onAction: () =>
                    ref.invalidate(technicalDetailsControllerProvider),
              ),
              data: (details) => Column(
                children: [
                  _IdentityRow(
                    label: l10n.homeLabelUser,
                    value: details.userId,
                  ),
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
            ),
      ],
    );
  }
}

class _IdentityRow extends StatelessWidget {
  const _IdentityRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.xs),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: RelaySpacing.xxl * 2,
            child: Text(label, style: Theme.of(context).textTheme.labelLarge),
          ),
          Expanded(child: SelectableText(value)),
        ],
      ),
    );
  }
}
