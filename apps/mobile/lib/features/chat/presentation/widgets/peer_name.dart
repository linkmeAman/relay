import '../../../../core/l10n/app_localizations.dart';

String peerName(
  AppLocalizations l10n,
  String handle, {
  required bool deleted,
}) => deleted ? l10n.deletedUser : '@$handle';
