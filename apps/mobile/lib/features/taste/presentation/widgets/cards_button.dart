import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../application/taste_deck.dart';
import '../taste_routes.dart';

/// Leads to the cards, or to the counts when nothing is left to sort: the way
/// to the cards would end at once.
class CardsButton extends StatelessWidget {
  const CardsButton(this.deck, {super.key, this.quiet = false});

  /// Null while it loads, or when that failed.
  final TasteDeck? deck;

  /// Something else is the main button of the page.
  final bool quiet;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final counts = switch (deck) {
      final deck? => deck.finished && deck.skipped.isEmpty && deck.started,
      null => false,
    };
    return RelayButton(
      label: counts ? l10n.tasteSeeYours : l10n.tasteDeckOpen,
      size: RelayButtonSize.large,
      variant: quiet ? RelayButtonVariant.tonal : RelayButtonVariant.primary,
      expand: true,
      onPressed: () => context.pushNamed(
        counts ? TasteRoutes.yoursName : TasteRoutes.deckName,
      ),
    );
  }
}
