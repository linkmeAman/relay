import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';

String peerName(
  AppLocalizations l10n,
  String handle, {
  required bool deleted,
}) => deleted ? l10n.deletedUser : '@$handle';

/// [name] as it is drawn: in a right-to-left language the `@` stays in front of
/// it. Only for drawing: copying, searching and the labels of chat rows take the
/// plain name.
String shownName(BuildContext context, String name) =>
    name.startsWith('@') && Directionality.of(context) == TextDirection.rtl
    ? '\u2066$name\u2069'
    : name;
