import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/campfire_providers.dart';
import '../campfire_routes.dart';

/// The same guest entry on Welcome and the two sign-in pages.
class GuestCampfireEntry extends ConsumerWidget {
  const GuestCampfireEntry({super.key, this.card = false, this.enabled = true});

  final bool card;
  final bool enabled;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(guestCampfireAvailableProvider)) {
      return const SizedBox.shrink();
    }
    final l10n = AppLocalizations.of(context);
    void open() => pushOnce(
      context,
      CampfireRoutes.name,
      pathParameters: {
        CampfireRoutes.puzzleParam: ref.read(campfireDailyIdProvider)(),
      },
    );
    if (!card) {
      return RelayButton(
        label: l10n.guestPlay,
        variant: RelayButtonVariant.text,
        onPressed: enabled ? open : null,
      );
    }
    final scheme = Theme.of(context).colorScheme;
    return Card(
      child: ListTile(
        enabled: enabled,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.lg),
        ),
        leading: Container(
          padding: const EdgeInsets.all(RelaySpacing.md),
          decoration: BoxDecoration(
            color: scheme.primaryContainer,
            borderRadius: BorderRadius.circular(RelayRadius.md),
          ),
          child: Icon(
            Icons.local_fire_department_rounded,
            color: scheme.onPrimaryContainer,
          ),
        ),
        title: Text(l10n.guestPlay),
        subtitle: Text(l10n.guestEntryBody),
        trailing: const Icon(Icons.chevron_right_rounded),
        onTap: open,
      ),
    );
  }
}
