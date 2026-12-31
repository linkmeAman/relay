import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/campfire_providers.dart';
import '../../domain/campfire_game.dart';
import '../campfire_routes.dart';
import '../campfire_texts.dart';
import 'camp_square.dart';
import 'campfire_tap_area.dart';

/// Today's puzzle on the Chats page: how far it is, and the way to it. It takes
/// the width it gets.
class CampfireTile extends ConsumerStatefulWidget {
  const CampfireTile({super.key});

  @override
  ConsumerState<CampfireTile> createState() => _CampfireTileState();
}

class _CampfireTileState extends ConsumerState<CampfireTile> {
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    // The day may have changed while the phone slept.
    _lifecycle = AppLifecycleListener(
      onResume: () => ref.invalidate(campfireTodayProvider),
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  void _open() {
    // Asked now, so that it is always today's.
    final today = ref.read(campfireDailyIdProvider)();
    pushOnce(
      context,
      CampfireRoutes.name,
      pathParameters: {CampfireRoutes.puzzleParam: today},
    );
  }

  /// The state in words, with the time written by [time].
  String _words(AppLocalizations l10n, String Function(int seconds) time) =>
      switch (ref.watch(campfireTodayProvider).value) {
        // Loading or failed: the page itself tells more.
        null => l10n.campfireToday,
        final CampfireGame game when game.isSolved => l10n.campfireTileSolved(
          time(game.seconds),
        ),
        final game when game.filled > 0 || game.hints > 0 =>
          l10n.campfireTileGoing(time(game.seconds)),
        _ => l10n.campfireTileReady,
      };

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final on = theme.colorScheme.onPrimaryContainer;
    return CampfireTapArea(
      color: theme.colorScheme.primaryContainer,
      radius: RelayRadius.lg,
      onTap: _open,
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              children: [
                Icon(campfireIcon, size: RelaySize.iconDense, color: on),
                const SizedBox(width: RelaySpacing.sm),
                Expanded(
                  child: Text(
                    l10n.campfireTitle,
                    style: theme.textTheme.titleMedium?.copyWith(color: on),
                  ),
                ),
              ],
            ),
            const SizedBox(height: RelaySpacing.sm),
            Text(
              _words(l10n, campfireTime),
              semanticsLabel: _words(
                l10n,
                (seconds) => campfireTimeSpoken(l10n, seconds),
              ),
              style: theme.textTheme.bodyMedium?.copyWith(color: on),
            ),
          ],
        ),
      ),
    );
  }
}
