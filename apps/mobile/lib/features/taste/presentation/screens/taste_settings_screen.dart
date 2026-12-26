import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';

/// The profile, pausing, introductions and leaving. Nothing shows as done
/// before the server confirmed it.
class TasteSettingsScreen extends ConsumerWidget {
  const TasteSettingsScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final controller = ref.read(tasteAccessProvider.notifier);
    Future<void> run(Future<TasteResult?> change) async {
      final result = await change;
      if (context.mounted) showTasteFailure(context, result);
    }

    return TasteGate<TasteMember>(
      title: l10n.tasteSettings,
      topBanner: topBanner,
      builder: (_, member, changing) {
        final membership = member.membership;
        final paused = membership.paused;
        return RelayScaffold(
          title: l10n.tasteSettings,
          topBanner: topBanner,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (paused) ...[
                RelayBanner(
                  message: l10n.tastePausedNote,
                  kind: RelayBannerKind.info,
                ),
                const SizedBox(height: RelaySpacing.lg),
              ],
              RelaySection(
                children: [
                  RelaySettingsRow(
                    icon: Icons.person_rounded,
                    title: l10n.tasteProfileEdit,
                    subtitle: membership.profile.nickname,
                    chevron: true,
                    onTap: () => context.pushNamed(TasteRoutes.profileName),
                  ),
                  SwitchListTile(
                    secondary: const Icon(Icons.waving_hand_rounded),
                    title: Text(l10n.tasteConsentIntroductions),
                    subtitle: Text(l10n.tasteConsentIntroductionsHelp),
                    value: membership.introductions,
                    onChanged: changing
                        ? null
                        : (on) =>
                              run(controller.setIntroductions(membership, on)),
                  ),
                  RelaySettingsRow(
                    icon: paused
                        ? Icons.play_arrow_rounded
                        : Icons.pause_rounded,
                    title: paused ? l10n.tasteResume : l10n.tastePause,
                    subtitle: paused ? null : l10n.tastePauseSubtitle,
                    onTap: changing
                        ? null
                        : () => run(controller.setPaused(membership, !paused)),
                  ),
                ],
              ),
              const SizedBox(height: RelaySpacing.lg),
              RelaySection(
                children: [
                  RelaySettingsRow(
                    icon: Icons.delete_rounded,
                    title: l10n.tasteLeave,
                    destructive: true,
                    onTap: changing
                        ? null
                        : () => leaveTaste(context, ref, membership.id),
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }
}
