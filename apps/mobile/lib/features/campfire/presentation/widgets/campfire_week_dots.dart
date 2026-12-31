import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/campfire_providers.dart';
import 'camp_square.dart';

/// Seven dots for the week around [day]: a fire on the days whose puzzle is
/// solved. Without an answer there are none; nothing on the page needs them.
class CampfireWeekDots extends ConsumerWidget {
  const CampfireWeekDots(this.day, {super.key});

  final DateTime day;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final week = ref
        .watch(campfireWeekProvider(DateTime(day.year, day.month, day.day)))
        .value;
    if (week == null) return const SizedBox.shrink();
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final locale = Localizations.localeOf(context).toLanguageTag();
    final solved = [
      for (final (:day, :solved) in week)
        if (solved) DateFormat.EEEE(locale).format(day),
    ];
    final count = l10n.campfireWeek(solved.length);
    return Semantics(
      container: true,
      label: solved.isEmpty
          ? count
          : l10n.campfireWeekSpoken(count, solved.join(', ')),
      excludeSemantics: true,
      child: Column(
        children: [
          Row(
            children: [
              for (final (:day, :solved) in week)
                Expanded(
                  child: Column(
                    children: [
                      Container(
                        width: RelayAvatarSize.sm,
                        height: RelayAvatarSize.sm,
                        decoration: BoxDecoration(
                          shape: BoxShape.circle,
                          color: solved ? scheme.primaryContainer : null,
                          border: solved
                              ? null
                              : Border.all(color: scheme.outline),
                        ),
                        child: solved
                            ? Icon(
                                campfireIcon,
                                size: RelaySize.iconDense,
                                color: scheme.primary,
                              )
                            : null,
                      ),
                      const SizedBox(height: RelaySpacing.xs),
                      Text(
                        DateFormat('EEEEE', locale).format(day),
                        style: theme.textTheme.labelMedium?.copyWith(
                          color: scheme.onSurfaceVariant,
                        ),
                      ),
                    ],
                  ),
                ),
            ],
          ),
          const SizedBox(height: RelaySpacing.sm),
          Text(
            count,
            textAlign: TextAlign.center,
            style: theme.textTheme.bodyMedium?.copyWith(
              color: scheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}
