import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/application/taste_pictures.dart';
import 'package:relay/features/taste/presentation/screens/introduction_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_deck_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_hub_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_join_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_profile_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_settings_screen.dart';
import 'package:relay/features/taste/presentation/screens/your_taste_screen.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';

import 'taste_fakes.dart';

export 'taste_fakes.dart';

/// The Memes screens on their routes, with nothing else of the app.
class TasteApp {
  TasteApp(this.repository, {DateTime? today}) {
    container = ProviderContainer(
      overrides: [
        ...tasteOverrides(repository),
        tastePictureCheckProvider.overrideWithValue((_) async {}),
        tasteClockProvider.overrideWithValue(
          () => today ?? DateTime(2026, 12, 26, 15),
        ),
      ],
    );
    addTearDown(container.dispose);
  }

  final FakeTasteRepository repository;
  late final ProviderContainer container;

  /// The chats that a match opened.
  final List<String> opened = [];

  late final GoRouter router = GoRouter(
    initialLocation: TasteRoutes.hub,
    routes: [
      GoRoute(
        path: TasteRoutes.hub,
        name: TasteRoutes.hubName,
        builder: (_, _) => const TasteHubScreen(),
        routes: [
          GoRoute(
            path: TasteRoutes.joinSegment,
            name: TasteRoutes.joinName,
            builder: (_, _) => const TasteJoinScreen(),
          ),
          GoRoute(
            path: TasteRoutes.deckSegment,
            name: TasteRoutes.deckName,
            builder: (_, _) => const TasteDeckScreen(),
          ),
          GoRoute(
            path: TasteRoutes.yoursSegment,
            name: TasteRoutes.yoursName,
            builder: (_, _) => const YourTasteScreen(),
          ),
          GoRoute(
            path: TasteRoutes.introductionSegment,
            name: TasteRoutes.introductionName,
            builder: (_, _) => const IntroductionScreen(),
          ),
          GoRoute(
            path: TasteRoutes.settingsSegment,
            name: TasteRoutes.settingsName,
            builder: (_, _) => const TasteSettingsScreen(),
            routes: [
              GoRoute(
                path: TasteRoutes.profileSegment,
                name: TasteRoutes.profileName,
                builder: (_, _) => const TasteProfileScreen(),
              ),
            ],
          ),
        ],
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        builder: (_, state) {
          opened.add(state.pathParameters[AppRoutes.conversationIdParam]!);
          return const SizedBox();
        },
      ),
      GoRoute(
        path: AppRoutes.chats,
        name: AppRoutes.chatsName,
        builder: (_, _) => const Scaffold(),
      ),
      GoRoute(path: elsewhere, builder: (_, _) => const Scaffold()),
    ],
  );

  /// A page outside the area.
  static const String elsewhere = '/elsewhere';

  /// Leaves the area.
  Future<void> goAway(WidgetTester tester) async {
    router.go(elsewhere);
    // Nothing of the area may stay on the screen that keeps turning.
    await tester.pumpAndSettle();
  }

  /// Comes back to the page [name] of the area.
  Future<void> comeBack(
    WidgetTester tester, {
    String name = TasteRoutes.hubName,
    bool settle = true,
  }) async {
    router.goNamed(name);
    if (settle) {
      await tester.pumpAndSettle();
    } else {
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
    }
  }

  String get location => router.state.uri.path;

  /// Shows [name], or the first screen. A test that holds an answer back does
  /// not settle: something on the screen keeps turning.
  Future<void> pump(
    WidgetTester tester, {
    String name = TasteRoutes.hubName,
    bool settle = true,
    double textScale = 1,
    Brightness brightness = Brightness.light,
    bool stillness = false,
  }) async {
    addTearDown(router.dispose);
    router.goNamed(name);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(
          theme: brightness == Brightness.light
              ? AppTheme.forLook(RelayLook.fresh)
              : AppTheme.forLook(RelayLook.pop),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, inner) => MediaQuery(
            data: MediaQuery.of(context).copyWith(
              textScaler: TextScaler.linear(textScale),
              disableAnimations: stillness,
            ),
            child: inner!,
          ),
          routerConfig: router,
        ),
      ),
    );
    settle ? await tester.pumpAndSettle() : await tester.pump();
  }

  /// Another account signs in, with [next] as its area.
  void changeAccount(FakeTasteRepository next, {String account = 'b'}) =>
      container.updateOverrides([
        ...tasteOverrides(next, account: account),
        tastePictureCheckProvider.overrideWithValue((_) async {}),
        tasteClockProvider.overrideWithValue(() => DateTime(2026, 12, 26, 15)),
      ]);
}

/// Taps the last widget with [text], scrolled into view.
Future<void> tapText(WidgetTester tester, String text) async {
  final finder = find.text(text).last;
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

Future<void> typeInto(WidgetTester tester, String key, String text) async {
  final field = find.descendant(
    of: find.byKey(ValueKey(key)),
    matching: find.byType(EditableText),
  );
  await tester.ensureVisible(field);
  await tester.enterText(field, text);
  await tester.pumpAndSettle();
}

/// A phone of this size for the rest of the test.
void usePhone(WidgetTester tester, Size size) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}
