import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/campfire_play_controller.dart';
import '../../application/campfire_play_state.dart';
import '../../domain/campfire_game.dart';
import '../../domain/campfire_rules.dart';

const List<CampfireRule> _nightFirstRules = [
  CampfireRule.wet,
  CampfireRule.wind,
  CampfireRule.smokeSquare,
  CampfireRule.smoke,
  CampfireRule.row,
  CampfireRule.column,
  CampfireRule.camp,
  CampfireRule.touch,
];

List<String> _brokenSentences(
  AppLocalizations l10n,
  Set<CampfireRule> broken, {
  required List<CampfireRule> order,
  required bool hasWrongFires,
}) => [
  for (final rule in order)
    if (broken.contains(rule))
      switch (rule) {
        CampfireRule.row => l10n.campfireWrongRow,
        CampfireRule.column => l10n.campfireWrongColumn,
        CampfireRule.camp => l10n.campfireWrongCamp,
        CampfireRule.touch => l10n.campfireWrongTouch,
        CampfireRule.wet => l10n.campfireNightWrongWet,
        CampfireRule.wind => l10n.campfireNightWrongWind,
        CampfireRule.smokeSquare => l10n.campfireNightWrongSmokeSquare,
        CampfireRule.smoke =>
          hasWrongFires
              ? l10n.campfireNightWrongSmoke
              : l10n.campfireNightWrongSmokeMissing,
      },
];

String _hintSentence(AppLocalizations l10n, CampfireHint hint, int size) =>
    switch (hint) {
      PlaceFire(:final cell) => l10n.campfireHintPlaced(
        cell ~/ size + 1,
        cell % size + 1,
      ),
      RemoveFire(:final cell) => l10n.campfireHintRemoved(
        cell ~/ size + 1,
        cell % size + 1,
      ),
    };

/// The broken rule or hint shown in place of the night strip on a compact
/// screen so it stays visible above the board.
class CampfireStripNote extends StatelessWidget {
  const CampfireStripNote({
    super.key,
    required this.size,
    required this.broken,
    required this.hasWrongFires,
    this.hint,
  });

  final int size;
  final Set<CampfireRule> broken;
  final bool hasWrongFires;
  final CampfireHint? hint;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sentences = broken.isNotEmpty
        ? _brokenSentences(
            l10n,
            broken,
            order: _nightFirstRules,
            hasWrongFires: hasWrongFires,
          )
        : [if (hint case final hint?) _hintSentence(l10n, hint, size)];
    if (sentences.isEmpty) return const SizedBox.shrink();
    final isError = broken.isNotEmpty;
    final background = isError
        ? scheme.errorContainer
        : scheme.surfaceContainerHigh;
    final foreground = isError ? scheme.onErrorContainer : scheme.onSurface;
    final icon = isError
        ? Icons.error_rounded
        : Icons.lightbulb_outline_rounded;
    return Semantics(
      container: true,
      liveRegion: true,
      label: sentences.join(' '),
      child: Container(
        alignment: AlignmentDirectional.centerStart,
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.md,
          vertical: RelaySpacing.xs,
        ),
        decoration: BoxDecoration(
          color: background,
          borderRadius: BorderRadius.circular(RelayRadius.md),
        ),
        child: ExcludeSemantics(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              Icon(icon, size: RelaySize.iconDense, color: foreground),
              const SizedBox(width: RelaySpacing.sm),
              Flexible(
                child: Text(
                  sentences.first,
                  textAlign: TextAlign.start,
                  style: theme.textTheme.bodySmall?.copyWith(color: foreground),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The words under the board: what did not work, which rule is broken, what a
/// hint did, or else the rules.
class CampfireNote extends ConsumerStatefulWidget {
  const CampfireNote({
    super.key,
    required this.puzzleId,
    required this.size,
    required this.broken,
    this.hasWrongFires = false,
    this.compact = false,
    this.hasStrip = false,
  });

  final String puzzleId;
  final int size;
  final Set<CampfireRule> broken;
  final bool hasWrongFires;
  final bool compact;
  final bool hasStrip;

  @override
  ConsumerState<CampfireNote> createState() => _CampfireNoteState();
}

class _CampfireNoteState extends ConsumerState<CampfireNote> {
  @override
  void initState() {
    super.initState();
    if (widget.compact) {
      final current = ref.read(campfirePlayProvider(widget.puzzleId));
      if (current is CampfirePlay && current.trouble != null) {
        WidgetsBinding.instance.addPostFrameCallback(
          (_) => _scrollTroubleIntoView(),
        );
      }
    }
  }

  @override
  void didUpdateWidget(CampfireNote oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.compact && !oldWidget.compact) {
      final current = ref.read(campfirePlayProvider(widget.puzzleId));
      if (current is CampfirePlay && current.trouble != null) {
        WidgetsBinding.instance.addPostFrameCallback(
          (_) => _scrollTroubleIntoView(),
        );
      }
    }
  }

  void _scrollTroubleIntoView() {
    if (!mounted || Scrollable.maybeOf(context) == null) return;
    Scrollable.ensureVisible(
      context,
      alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
      duration: RelayMotion.of(context, RelayMotion.short),
      curve: RelayMotion.standard,
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final provider = campfirePlayProvider(widget.puzzleId);
    ref.listen(
      provider.select((state) => state is CampfirePlay ? state.trouble : null),
      (previous, next) {
        if (widget.compact && next != null && next != previous) {
          WidgetsBinding.instance.addPostFrameCallback(
            (_) => _scrollTroubleIntoView(),
          );
        }
      },
    );
    final (hint, trouble) = ref.watch(
      provider.select(
        (state) =>
            state is CampfirePlay ? (state.hint, state.trouble) : (null, null),
      ),
    );
    if (trouble != null) {
      return RelayBanner(
        kind: RelayBannerKind.error,
        message: switch (trouble) {
          CampfireTrouble.save => l10n.campfireSaveFailed,
          CampfireTrouble.hint => l10n.campfireHintFailed,
        },
        actionLabel: l10n.actionRetry,
        onAction: () => ref.read(provider.notifier).retry(),
      );
    }
    if (widget.compact && widget.hasStrip) {
      return const SizedBox.shrink();
    }
    final scheme = Theme.of(context).colorScheme;
    final (icon, color, text) = widget.broken.isNotEmpty
        ? (
            Icons.error_rounded,
            scheme.error,
            _brokenSentences(
              l10n,
              widget.broken,
              order: CampfireRule.values,
              hasWrongFires: widget.hasWrongFires,
            ).join(' '),
          )
        : hint != null
        ? (
            Icons.lightbulb_outline_rounded,
            scheme.onSurface,
            _hintSentence(l10n, hint, widget.size),
          )
        : (null, scheme.onSurfaceVariant, l10n.campfireRule);
    return Semantics(
      container: true,
      liveRegion: true,
      child: Row(
        mainAxisAlignment: MainAxisAlignment.center,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (icon != null) ...[
            Icon(icon, size: RelaySize.iconDense, color: color),
            const SizedBox(width: RelaySpacing.sm),
          ],
          Flexible(
            child: Text(
              text,
              textAlign: icon == null ? TextAlign.center : TextAlign.start,
              style: Theme.of(context).textTheme.bodyMedium
                  ?.copyWith(color: color),
            ),
          ),
        ],
      ),
    );
  }
}
