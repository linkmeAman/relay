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

/// What the last step did, and after a like the optional word. Its height
/// never changes, so the cards stay where they are.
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

  /// The shares of a row that the words take, by their length.
  static const Map<TasteTone, int> _shares = {
    TasteTone.soMe: 5,
    TasteTone.darkButFunny: 7,
    TasteTone.sendingToFriend: 9,
  };

  /// What a chosen chip needs beside its word.
  static const double _chipSides =
      RelaySpacing.md * 2 + RelaySize.iconStatus + RelaySpacing.xs;

  static TextStyle? _style(BuildContext context) =>
      Theme.of(context).textTheme.labelMedium;

  static double _chips(BuildContext context) => math.max(
    RelaySize.touch,
    MediaQuery.textScalerOf(context).scale(RelaySpacing.xl) + RelaySpacing.md,
  );

  /// The height it takes at [width]: the longest note, and the words.
  static double heightAt(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    final note = [
      l10n.tasteHint,
      l10n.tasteUnsaved,
      l10n.tasteTakenBack,
      l10n.tasteNotedPass,
      l10n.tasteNotedSkip,
      l10n.tasteWhyLiked,
    ].map((text) => textHeight(context, text, _style(context), width));
    return note.reduce(math.max) + RelaySpacing.xs + _chips(context);
  }

  /// Whether the words stand beside each other, whole, also a chosen one.
  static bool _inOneRow(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    final shares = _shares.values.fold(0, (sum, share) => sum + share);
    final room = width - RelaySpacing.sm * (_shares.length - 1);
    // Two lines fit in a chip as long as the words are not enlarged much.
    return _chips(context) <= RelaySize.touch &&
        _shares.entries.every(
          (entry) => textFits(
            context,
            toneLabel(l10n, entry.key),
            _style(context),
            room * entry.value / shares - _chipSides,
            lines: 2,
          ),
        );
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final liked = deck.last?.answer == TasteAnswer.like;
      return SizedBox(
        height: heightAt(context, constraints.maxWidth),
        child: liked
            ? Column(
                children: [
                  _note(context),
                  const SizedBox(height: RelaySpacing.xs),
                  Expanded(child: _words(context, constraints.maxWidth)),
                ],
              )
            : Center(child: _note(context)),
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
    if (_inOneRow(context, width)) {
      return Row(
        mainAxisAlignment: MainAxisAlignment.center,
        spacing: RelaySpacing.sm,
        children: [
          for (final MapEntry(key: tone, value: share) in _shares.entries)
            Flexible(flex: share, child: chip(tone)),
        ],
      );
    }
    // Whole words that scroll sideways, rather than cut ones.
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: Row(
        spacing: RelaySpacing.sm,
        children: [for (final tone in _shares.keys) chip(tone)],
      ),
    );
  }
}
