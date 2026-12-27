import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_journey.dart';

/// The three steps of Memes, with the present one marked.
class TasteJourney extends StatelessWidget {
  const TasteJourney(this.step, {super.key});

  /// 1 sort memes, 2 we look, 3 meet.
  final int step;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayJourney(
      steps: [l10n.tasteStepSort, l10n.tasteStepLook, l10n.tasteStepMeet],
      step: step,
      doneLabel: l10n.tasteStepDone,
      nowLabel: l10n.tasteStepNow,
      upcomingLabel: l10n.tasteStepLater,
    );
  }
}
