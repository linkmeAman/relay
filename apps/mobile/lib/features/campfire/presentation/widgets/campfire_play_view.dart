import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_typography.dart';
import '../../application/campfire_play_controller.dart';
import '../../application/campfire_play_state.dart';
import '../../domain/campfire_puzzle.dart';
import '../../domain/campfire_rules.dart';
import '../campfire_texts.dart';
import 'campfire_board.dart';
import 'campfire_night_strip.dart';
import 'campfire_note.dart';

/// A puzzle being solved: which one and the timer, the night strip on daily
/// puzzles, the board, and one note.
class CampfirePlayView extends ConsumerWidget {
  const CampfirePlayView({
    super.key,
    required this.puzzleId,
    required this.today,
    this.header,
  });

  final String puzzleId;

  /// The day the page was opened.
  final DateTime today;

  /// Lies above everything and scrolls away with it.
  final Widget? header;

  /// About what the info, a two-line note, and gaps take without a night strip.
  static const double _texts = 112;
  static const double _textsCompact = 104;
  static const double _stripReserve = 84;
  static const double _stripReserveCompact = 60;
  static const double _compactHeaderReserve = 88;

  /// A square is at least a touch target (UID-008) wherever the page is wide
  /// enough; the space beside the board shrinks for it. Seven squares don't fit
  /// on 320 dp and eight not below 392 dp: there they are as large as the width
  /// allows.
  static double _sideFor(
    BoxConstraints room,
    int size, {
    required bool compact,
    required bool hasStrip,
  }) {
    final touch = size * RelaySize.touch;
    final minWidth = room.maxWidth - RelaySpacing.lg * 2;
    final widthSide = math.min(
      RelayLayout.formWidth,
      math.max(minWidth, math.min(room.maxWidth - RelaySpacing.xs * 2, touch)),
    );
    final maxHeight = compact && hasStrip && widthSide < touch
        ? math.max(minWidth, room.maxHeight - _compactHeaderReserve)
        : math.max(touch, room.maxHeight);
    // On a phone that lies on its side, the whole board stays in sight if its
    // squares allow it.
    return math.min(widthSide, maxHeight);
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final provider = campfirePlayProvider(puzzleId);
    // Without the timer, which changes every second (UID-030).
    final board = ref.watch(
      provider.select(
        (state) => switch (state) {
          CampfirePlay(:final game, :final hint) => (
            size: game.size,
            areas: game.areas,
            cells: game.cells,
            conflicts: game.conflicts,
            night: game.night,
            nightBroken: game.nightBroken,
            hint: hint,
          ),
          _ => null,
        },
      ),
    );
    if (board == null) return const SizedBox.shrink();
    final hasStrip = CampfirePuzzle.parse(puzzleId) is DailyCampfire;
    final mistakes = campfireMistakes(
      size: board.size,
      areas: board.areas,
      board: board.cells,
      conflicts: board.conflicts,
      night: board.night,
      nightBroken: board.nightBroken,
    );
    return LayoutBuilder(
      builder: (context, room) {
        final compact = room.maxHeight < 540;
        final compactStrip = compact && hasStrip;
        final side = _sideFor(
          room,
          board.size,
          compact: compact,
          hasStrip: hasStrip,
        );
        final gap = compact ? RelaySpacing.sm : RelaySpacing.md;
        final stripGap = compactStrip ? RelaySpacing.xs : gap;
        final reserved =
            (compact ? _textsCompact : _texts) +
            (hasStrip ? (compact ? _stripReserveCompact : _stripReserve) : 0);
        // It depends on nothing that changes, so the board never moves under a
        // finger.
        final above = math.max(
          stripGap,
          (room.maxHeight - side - reserved) / 2,
        );
        final showTopNote =
            compactStrip && (mistakes.rules.isNotEmpty || board.hint != null);
        Widget text(Widget child) => Padding(
          padding: const EdgeInsets.symmetric(horizontal: RelaySpacing.lg),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: RelayLayout.formWidth),
            child: child,
          ),
        );
        return SingleChildScrollView(
          padding: compactStrip
              ? const EdgeInsets.only(bottom: RelaySpacing.sm)
              : const EdgeInsets.symmetric(vertical: RelaySpacing.sm),
          child: Column(
            children: [
              ?header,
              text(_Info(puzzleId: puzzleId, size: board.size, today: today)),
              if (hasStrip) ...[
                SizedBox(height: stripGap),
                text(
                  Stack(
                    children: [
                      Visibility(
                        visible: !showTopNote,
                        maintainSize: true,
                        maintainAnimation: true,
                        maintainState: true,
                        child: CampfireNightStrip(
                          night: board.night,
                          compact: compact,
                          excludeSemantics: showTopNote,
                        ),
                      ),
                      if (showTopNote)
                        Positioned.fill(
                          child: CampfireStripNote(
                            size: board.size,
                            broken: mistakes.rules,
                            hasWrongFires: mistakes.cells.isNotEmpty,
                            hint: board.hint,
                          ),
                        ),
                    ],
                  ),
                ),
              ],
              SizedBox(height: above),
              Center(
                child: CampfireBoard(
                  size: board.size,
                  areas: board.areas,
                  cells: board.cells,
                  wrong: mistakes.cells,
                  night: board.night,
                  side: side,
                  onTap: (cell) => ref.read(provider.notifier).tap(cell),
                  onFire: (cell) => ref.read(provider.notifier).setFire(cell),
                ),
              ),
              SizedBox(height: gap),
              text(
                CampfireNote(
                  puzzleId: puzzleId,
                  size: board.size,
                  broken: mistakes.rules,
                  hasWrongFires: mistakes.cells.isNotEmpty,
                  compact: compact,
                  hasStrip: hasStrip,
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}

class _Info extends StatelessWidget {
  const _Info({
    required this.puzzleId,
    required this.size,
    required this.today,
  });

  final String puzzleId;
  final int size;
  final DateTime today;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final style = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final name = campfirePuzzleName(context, puzzleId, today: today);
    final camps = l10n.campfireCamps(size);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(
          child: Text(
            name == null ? camps : l10n.campfireInfo(name, camps),
            style: style,
          ),
        ),
        const SizedBox(width: RelaySpacing.lg),
        _Timer(puzzleId, style),
      ],
    );
  }
}

/// Quiet: a screen reader says it only when asked.
class _Timer extends ConsumerWidget {
  const _Timer(this.puzzleId, this.style);

  final String puzzleId;
  final TextStyle? style;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final seconds = ref.watch(
      campfirePlayProvider(puzzleId)
          .select((state) => state is CampfirePlay ? state.game.seconds : 0),
    );
    return Text(
      campfireTime(seconds),
      semanticsLabel: l10n.campfireTimer(campfireTimeSpoken(l10n, seconds)),
      style: style?.copyWith(fontFeatures: RelayTypography.tabular),
    );
  }
}
