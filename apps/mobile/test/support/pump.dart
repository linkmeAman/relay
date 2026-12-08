import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

/// Pumps a single screen under ProviderScope with test overrides and the real
/// localization delegates, so screens resolve their copy like the app does.
Widget relayTestApp(
  Widget child, {
  List<Override> overrides = const [],
  TextScaler textScaler = TextScaler.noScaling,
}) {
  return ProviderScope(
    overrides: overrides,
    child: MaterialApp(
      theme: AppTheme.light(),
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      builder: (context, inner) => MediaQuery(
        data: MediaQuery.of(context).copyWith(textScaler: textScaler),
        child: inner!,
      ),
      home: child,
    ),
  );
}

/// The 200% text scale every screen and component must survive (UID-011).
const TextScaler doubleTextScaler = TextScaler.linear(2);
