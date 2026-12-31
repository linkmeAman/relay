import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../application/taste_deck.dart';
import '../taste_routes.dart';

/// Leads to the cards, or to the counts when nothing is left to sort: the way
/// to the cards would end at once.
class CardsButton extends StatelessWidget {
  const CardsButton(
    this.deck, {
    super.key,
    this.variant = RelayButtonVariant.primary,
    this.more = false,
    this.replaces = false,
  });

  /// Null while it loads, or when that failed.
  final TasteDeck? deck;

  final RelayButtonVariant variant;

  /// Whether the person has sorted enough and may go on.
  final bool more;

  /// Opens in place of the page it is on, which is out of date afterwards.
  final bool replaces;

  /// Whether nothing is left to sort in [deck].
  static bool leadsToCounts(TasteDeck? deck) =>
      deck != null && deck.finished && deck.skipped.isEmpty && deck.started;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final counts = leadsToCounts(deck);
    final name = counts ? TasteRoutes.yoursName : TasteRoutes.deckName;
    return RelayButton(
      label: counts
          ? l10n.tasteSeeYours
          : more
          ? l10n.tasteSortMore
          : l10n.tasteDeckOpen,
      size: RelayButtonSize.large,
      variant: variant,
      expand: !replaces,
      onPressed: () => replaces
          ? context.pushReplacementNamed(name)
          : pushOnce(context, name),
    );
  }
}

/// The same way as one quiet row, where the page is about somebody.
class CardsRow extends StatelessWidget {
  const CardsRow(this.deck, {super.key});

  /// Null while it loads, or when that failed.
  final TasteDeck? deck;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final counts = CardsButton.leadsToCounts(deck);
    return RelaySection(
      children: [
        RelaySettingsRow(
          icon: counts ? Icons.bar_chart_rounded : Icons.style_rounded,
          title: counts ? l10n.tasteSeeYours : l10n.tasteSortMore,
          subtitle: switch (deck) {
            final deck? => l10n.tasteCardsLeft(deck.open.length),
            null => null,
          },
          chevron: true,
          onTap: () => pushOnce(
            context,
            counts ? TasteRoutes.yoursName : TasteRoutes.deckName,
          ),
        ),
      ],
    );
  }
}
