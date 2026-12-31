import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_marks.dart';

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
        // Large words need the room of the icon, or they break in the middle.
        Widget? tile(IconData icon) =>
            isLargeText(context) ? null : TasteTile.icon(icon);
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
                  actionLabel: l10n.tasteResume,
                  onAction: () => run(controller.setPaused(membership, false)),
                  actionEnabled: !changing,
                ),
                const SizedBox(height: RelaySpacing.lg),
              ],
              RelaySection(
                children: [
                  RelaySettingsRow(
                    icon: Icons.person_rounded,
                    title: l10n.tasteProfileEdit,
                    subtitle: l10n.tasteProfileSummary(
                      membership.profile.nickname,
                      membership.profile.city,
                    ),
                    chevron: true,
                    onTap: () => pushOnce(context, TasteRoutes.profileName),
                  ),
                ],
              ),
              const SizedBox(height: RelaySpacing.lg),
              RelaySection(
                children: [
                  SwitchListTile(
                    secondary: tile(Icons.waving_hand_rounded),
                    title: Text(l10n.tasteConsentIntroductions),
                    subtitle: Text(l10n.tasteConsentIntroductionsHelp),
                    value: membership.introductions,
                    onChanged: changing
                        ? null
                        : (on) =>
                              run(controller.setIntroductions(membership, on)),
                  ),
                  SwitchListTile(
                    secondary: tile(Icons.pause_rounded),
                    title: Text(l10n.tastePause),
                    subtitle: Text(l10n.tastePauseSubtitle),
                    value: paused,
                    onChanged: changing
                        ? null
                        : (on) => run(controller.setPaused(membership, on)),
                  ),
                ],
              ),
              const SizedBox(height: RelaySpacing.lg),
              RelaySection(
                children: [
                  RelaySettingsRow(
                    icon: Icons.delete_rounded,
                    title: l10n.tasteLeave,
                    subtitle: l10n.tasteLeaveHelp,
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
