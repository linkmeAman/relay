import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/campfire_play_controller.dart';
import '../../application/campfire_play_state.dart';
import 'campfire_tap_area.dart';

/// Undo, Hint and Clear under the board.
class CampfireActions extends ConsumerWidget {
  const CampfireActions(this.puzzleId, {super.key});

  final String puzzleId;

  /// More squares than this are not emptied without a question.
  static const int _clearsAtOnce = 3;

  Future<void> _clear(BuildContext context, WidgetRef ref, int filled) async {
    final controller = ref.read(campfirePlayProvider(puzzleId).notifier);
    if (filled > _clearsAtOnce) {
      final l10n = AppLocalizations.of(context);
      final confirmed = await RelayDialog.confirm(
        context,
        title: l10n.campfireClearTitle,
        body: l10n.campfireClearBody,
        confirmLabel: l10n.campfireClear,
        cancelLabel: l10n.actionCancel,
      );
      if (!confirmed || !context.mounted) return;
    }
    controller.clear();
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final (:canUndo, :filled, :waits) = ref.watch(
      campfirePlayProvider(puzzleId).select(
        (state) => switch (state) {
          CampfirePlay(:final canUndo, :final game, :final hinting) => (
            canUndo: canUndo,
            filled: game.filled,
            waits: hinting,
          ),
          _ => (canUndo: false, filled: 0, waits: true),
        },
      ),
    );
    CampfirePlayController controller() =>
        ref.read(campfirePlayProvider(puzzleId).notifier);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _Action(
          icon: Icons.undo_rounded,
          label: l10n.campfireUndo,
          onTap: waits || !canUndo ? null : () => controller().undo(),
        ),
        _Action(
          icon: Icons.lightbulb_outline_rounded,
          label: l10n.campfireHint,
          onTap: waits ? null : () => controller().hint(),
        ),
        _Action(
          icon: Icons.refresh_rounded,
          label: l10n.campfireClear,
          onTap: waits || filled == 0
              ? null
              : () => _clear(context, ref, filled),
        ),
      ],
    );
  }
}

class _Action extends StatelessWidget {
  const _Action({required this.icon, required this.label, required this.onTap});

  final IconData icon;
  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final off = onTap == null ? scheme.onSurface.withValues(alpha: 0.38) : null;
    return Expanded(
      child: CampfireTapArea(
        radius: RelayRadius.md,
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: RelaySpacing.sm),
          child: Column(
            children: [
              Icon(icon, size: RelaySize.icon, color: off ?? scheme.primary),
              const SizedBox(height: RelaySpacing.xs),
              Text(
                label,
                textAlign: TextAlign.center,
                style: theme.textTheme.titleSmall?.copyWith(color: off),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
