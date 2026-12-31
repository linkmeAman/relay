import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../domain/campfire_puzzle.dart';

/// The choice of a practice puzzle; gives its size, or null.
abstract final class CampfirePracticeSheet {
  static Future<int?> show(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelaySheet.show<int>(
      context,
      title: l10n.campfirePracticeTitle,
      child: Builder(
        builder: (context) => RelaySection(
          children: [
            for (final (index, name) in [
              l10n.campfireSmall,
              l10n.campfireMedium,
              l10n.campfireLarge,
            ].indexed)
              RelaySettingsRow(
                title: name,
                subtitle: l10n.campfireCamps(PracticeCampfire.sizes[index]),
                chevron: true,
                onTap: () =>
                    Navigator.of(context).pop(PracticeCampfire.sizes[index]),
              ),
          ],
        ),
      ),
    );
  }
}
