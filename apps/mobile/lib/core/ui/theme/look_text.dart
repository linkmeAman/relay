import '../../l10n/app_localizations.dart';
import 'relay_look.dart';

String lookName(AppLocalizations l10n, RelayLook look) => switch (look) {
  RelayLook.fresh => l10n.lookFresh,
  RelayLook.sunset => l10n.lookSunset,
  RelayLook.pop => l10n.lookPop,
};
