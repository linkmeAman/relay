import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

/// The 200% text scale every component must survive (UID-011).
const TextScaler doubleText = TextScaler.linear(2);

/// Wraps [child] like the app does: the Fresh theme, the real ARB
/// strings, and an optional text scale, reduced motion (UID-011, UID-012) and
/// screen reader.
Widget harness(
  Widget child, {
  TextScaler textScaler = TextScaler.noScaling,
  bool reduceMotion = false,
  bool screenReader = false,
  bool scroll = true,
}) {
  return appHarness(
    Scaffold(body: scroll ? SingleChildScrollView(child: child) : child),
    textScaler: textScaler,
    reduceMotion: reduceMotion,
    screenReader: screenReader,
  );
}

/// Like [harness], but [home] is the whole route, for components that bring
/// their own [Scaffold] or open routes.
Widget appHarness(
  Widget home, {
  TextScaler textScaler = TextScaler.noScaling,
  bool reduceMotion = false,
  bool screenReader = false,
}) {
  return MaterialApp(
    theme: AppTheme.forLook(RelayLook.fresh),
    localizationsDelegates: AppLocalizations.localizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    builder: (context, inner) => MediaQuery(
      data: MediaQuery.of(context).copyWith(
        textScaler: textScaler,
        disableAnimations: reduceMotion,
        accessibleNavigation: screenReader,
      ),
      child: inner!,
    ),
    home: home,
  );
}

/// A small phone surface (360×800 dp at 1×), the tightest layout we support.
void usePhone(WidgetTester tester, {Size size = const Size(360, 800)}) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

/// The scheme of the theme [harness] uses.
ColorScheme schemeOf(WidgetTester tester, Finder finder) =>
    Theme.of(tester.element(finder)).colorScheme;

/// A material_ui [Tooltip] with [message]. `find.byTooltip` cannot see one
/// that is excluded from semantics, as its type check targets the framework's
/// own Tooltip class.
Finder tooltipOf(String message) =>
    find.byWidgetPredicate((w) => w is Tooltip && w.message == message);

void noop() {}
