import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/theme/app_theme.dart';
import '../../../../core/ui/theme/look_controller.dart';
import '../../../../core/ui/theme/look_text.dart';
import '../../../../core/ui/theme/relay_look.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_radius.dart';

class LookScreen extends ConsumerWidget {
  const LookScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(lookControllerProvider);
    return RelayScaffold(
      title: l10n.lookTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            l10n.lookDescription,
            style: Theme.of(context).textTheme.bodyLarge,
          ),
          const SizedBox(height: RelaySpacing.xl),
          if (state.failed) ...[
            RelayBanner(
              message: l10n.lookSaveFailed,
              kind: RelayBannerKind.warning,
              actionLabel: l10n.lookTryAgain,
              onAction: () => ref.read(lookControllerProvider.notifier).retry(),
            ),
            const SizedBox(height: RelaySpacing.lg),
          ],
          LayoutBuilder(
            builder: (context, constraints) {
              final single =
                  constraints.maxWidth < 280 ||
                  MediaQuery.textScalerOf(context).scale(14) >= 28;
              final width = single
                  ? constraints.maxWidth
                  : (constraints.maxWidth - RelaySpacing.lg) / 2;
              return Wrap(
                spacing: RelaySpacing.lg,
                runSpacing: RelaySpacing.lg,
                children: [
                  for (final look in RelayLook.values)
                    SizedBox(
                      width: width,
                      child: _LookCard(
                        look: look,
                        name: lookName(l10n, look),
                        selected: state.look == look,
                        onTap: () => ref
                            .read(lookControllerProvider.notifier)
                            .select(look),
                      ),
                    ),
                ],
              );
            },
          ),
          const SizedBox(height: RelaySpacing.xl),
          Text(
            l10n.lookSavedLocally,
            textAlign: TextAlign.center,
            style: Theme.of(context).textTheme.bodyMedium,
          ),
        ],
      ),
    );
  }
}

class _LookCard extends StatelessWidget {
  const _LookCard({
    required this.look,
    required this.name,
    required this.selected,
    required this.onTap,
  });
  final RelayLook look;
  final String name;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Semantics(
      container: true,
      inMutuallyExclusiveGroup: true,
      checked: selected,
      selected: selected,
      label: name,
      button: true,
      onTap: onTap,
      child: ExcludeSemantics(
        child: Material(
          color: scheme.surfaceContainerHigh,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(RelayRadius.lg),
            side: BorderSide(
              color: selected
                  ? scheme.primary
                  : RelaySemanticColors.of(context).cardBorder,
              width: 2,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: Padding(
              padding: const EdgeInsets.all(RelaySpacing.md),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  _Preview(look: look),
                  const SizedBox(height: RelaySpacing.md),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          name,
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
                      ),
                      Icon(
                        selected
                            ? Icons.check_circle
                            : Icons.radio_button_unchecked,
                        color: selected ? scheme.primary : scheme.outline,
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Preview extends StatelessWidget {
  const _Preview({required this.look});
  final RelayLook look;

  @override
  Widget build(BuildContext context) {
    final theme = AppTheme.forLook(look);
    final scheme = theme.colorScheme;
    final art = theme.extension<RelaySemanticColors>()!.art;
    return ExcludeSemantics(
      child: Container(
        height: 144,
        padding: const EdgeInsets.all(RelaySpacing.sm),
        decoration: BoxDecoration(
          color: scheme.surface,
          borderRadius: BorderRadius.circular(RelayRadius.md),
        ),
        child: Stack(
          children: [
            Column(
              children: [
                for (final color in [art.fill1, art.fill2, art.fill3])
                  Expanded(
                    child: Container(
                      margin: const EdgeInsets.only(bottom: RelaySpacing.xs),
                      padding: const EdgeInsets.symmetric(
                        horizontal: RelaySpacing.sm,
                      ),
                      decoration: BoxDecoration(
                        color: scheme.surfaceContainerHigh,
                        borderRadius: BorderRadius.circular(
                          RelayRadius.settingsIcon,
                        ),
                      ),
                      child: Row(
                        children: [
                          CircleAvatar(radius: 8, backgroundColor: color),
                          const SizedBox(width: RelaySpacing.sm),
                          Expanded(
                            child: Column(
                              mainAxisAlignment: MainAxisAlignment.center,
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Container(
                                  height: 5,
                                  width: 54,
                                  color: scheme.onSurface,
                                ),
                                const SizedBox(height: RelaySpacing.xs),
                                Container(
                                  height: 4,
                                  width: 32,
                                  color: scheme.onSurfaceVariant,
                                ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
              ],
            ),
            PositionedDirectional(
              end: 0,
              bottom: 0,
              child: CircleAvatar(
                radius: 12,
                backgroundColor: scheme.primary,
                child: Icon(Icons.remove, size: 14, color: scheme.onPrimary),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
