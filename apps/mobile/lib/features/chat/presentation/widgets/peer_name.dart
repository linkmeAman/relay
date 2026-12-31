import '../../../../core/l10n/app_localizations.dart';

export '../../../../core/ui/formatting/relay_shown_name.dart';

String peerName(
  AppLocalizations l10n,
  String handle, {
  required bool deleted,
}) => deleted ? l10n.deletedUser : '@$handle';
