import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

/// Pumps a single screen under ProviderScope with test overrides and the real
/// localization delegates, so screens resolve their copy like the app does.
/// [alwaysUse24HourFormat] is the phone's clock setting (UID-015).
Widget relayTestApp(
  Widget child, {
  List<Override> overrides = const [],
  TextScaler textScaler = TextScaler.noScaling,
  bool alwaysUse24HourFormat = false,
  ThemeData? theme,
  TextDirection? direction,
}) {
  return ProviderScope(
    overrides: overrides,
    child: MaterialApp(
      theme: theme ?? AppTheme.forLook(RelayLook.fresh),
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      builder: (context, inner) {
        final media = MediaQuery(
          data: MediaQuery.of(context).copyWith(
            textScaler: textScaler,
            alwaysUse24HourFormat: alwaysUse24HourFormat,
          ),
          child: inner!,
        );
        return direction == null
            ? media
            : Directionality(textDirection: direction, child: media);
      },
      home: child,
    ),
  );
}

/// The 200% text scale every screen and component must survive (UID-011).
const TextScaler doubleTextScaler = TextScaler.linear(2);
