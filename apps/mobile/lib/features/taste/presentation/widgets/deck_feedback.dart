import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_deck.dart';
import '../../domain/taste_models.dart';
import 'taste_chip.dart';
import 'taste_labels.dart';
import 'text_room.dart';

/// What the last step did, and after a like the optional word. Both slots keep
/// their place and height so nothing jumps when a card is answered.
class DeckFeedback extends StatelessWidget {
  const DeckFeedback({
    super.key,
    required this.deck,
    required this.unsaved,
    required this.onTone,
  });

  final TasteDeck deck;
  final bool unsaved;
  final ValueChanged<TasteTone> onTone;

  static TextStyle? _style(BuildContext context) =>
      Theme.of(context).textTheme.labelMedium;

  static double _noteHeight(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    return [
          l10n.tasteHint,
          l10n.tasteUnsaved,
          l10n.tasteTakenBack,
          l10n.tasteNotedPass,
          l10n.tasteNotedSkip,
          l10n.tasteWhyLiked,
        ]
        .map((text) => textHeight(context, text, _style(context), width))
        .reduce(math.max);
  }

  static double _chips(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    // One line of labelMedium inside RelayChoiceChip (vertical sm*2 + 2dp border).
    return math.max(
      RelaySize.touch,
      textHeight(
            context,
            l10n.tasteToneSoMe,
            _style(context),
            double.infinity,
          ) +
          RelaySpacing.sm * 2 +
          RelaySpacing.xs,
    );
  }

  /// The height it takes at [width]: the longest note, and one line of chips.
  static double heightAt(BuildContext context, double width) =>
      _noteHeight(context, width) + RelaySpacing.xs + _chips(context);

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final liked = deck.last?.answer == TasteAnswer.like;
      final noteHeight = _noteHeight(context, constraints.maxWidth);
      final chipsHeight = _chips(context);
      return SizedBox(
        height: noteHeight + RelaySpacing.xs + chipsHeight,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              height: noteHeight,
              child: Align(
                alignment: Alignment.topCenter,
                child: _note(context),
              ),
            ),
            const SizedBox(height: RelaySpacing.xs),
            SizedBox(
              height: chipsHeight,
              child: liked ? _words(context, constraints.maxWidth) : null,
            ),
          ],
        ),
      );
    },
  );

  Widget _note(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Text(
      unsaved
          ? l10n.tasteUnsaved
          : switch (deck.last?.answer) {
              null => l10n.tasteHint,
              TasteAnswer.none => l10n.tasteTakenBack,
              TasteAnswer.pass => l10n.tasteNotedPass,
              TasteAnswer.skip => l10n.tasteNotedSkip,
              TasteAnswer.like => l10n.tasteWhyLiked,
            },
      textAlign: TextAlign.center,
      style: _style(context)
          ?.copyWith(color: Theme.of(context).colorScheme.onSurfaceVariant),
    );
  }

  Widget _words(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    Widget chip(TasteTone tone) => TasteChip(
      label: toneLabel(l10n, tone),
      selected: deck.last?.tone == tone,
      onTap: () => onTone(tone),
    );
    // One line that scrolls sideways when needed, never wrapping onto two lines.
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: ConstrainedBox(
        constraints: BoxConstraints(minWidth: width),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.center,
          spacing: RelaySpacing.sm,
          children: [for (final tone in TasteTone.values) chip(tone)],
        ),
      ),
    );
  }
}
