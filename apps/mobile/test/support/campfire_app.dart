import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/campfire_route.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_tile.dart';

import 'package:relay/features/campfire/domain/campfire_game.dart';

import 'campfire_fakes.dart';

export 'campfire_fakes.dart';

/// Campfire on its real route, over a page with only its tile.
class CampfireApp {
  CampfireApp({FakeCampfireRepository? repository, this.picker, this.clock})
    : repository = repository ?? FakeCampfireRepository();

  final FakeCampfireRepository repository;
  final FakeCampfireChatPicker? picker;
  final DateTime Function()? clock;

  late final GoRouter router = GoRouter(
    initialLocation: '/',
    routes: [
      GoRoute(
        path: '/',
        builder: (_, _) => const Scaffold(
          body: SafeArea(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(child: CampfireTile()),
                Expanded(child: SizedBox()),
              ],
            ),
          ),
        ),
      ),
      campfireRoute(
        page: (state, child) => MaterialPage(key: state.pageKey, child: child),
        topBanner: SizedBox.shrink,
      ),
    ],
  );

  String get location => router.state.uri.path;

  /// Opens [puzzleId], or stays on the page with the tile when it is null.
  Future<void> pump(
    WidgetTester tester, {
    String? puzzleId = campfireDailyId,
    Size size = const Size(392, 800),
    double textScale = 1,
    TextDirection direction = TextDirection.ltr,
    RelayLook look = RelayLook.fresh,
    bool settle = true,
  }) async {
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    addTearDown(router.dispose);
    final start = tester.binding.clock.now();
    await tester.pumpWidget(
      ProviderScope(
        overrides: campfireOverrides(
          repository,
          picker: picker,
          clock: clock,
          elapsed: () => tester.binding.clock.now().difference(start),
        ),
        child: MaterialApp.router(
          theme: AppTheme.forLook(look),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, inner) => MediaQuery(
            data: MediaQuery.of(context).copyWith(
              textScaler: TextScaler.linear(textScale),
              disableAnimations: true,
            ),
            child: Directionality(textDirection: direction, child: inner!),
          ),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();
    if (puzzleId != null) {
      router.push('/campfire/$puzzleId').ignore();
      if (settle) {
        await tester.pumpAndSettle();
      } else {
        await tester.pump();
        await tester.pump();
      }
    }
  }
}

/// A repository of somebody who knows the game, so no sheet opens by itself.
FakeCampfireRepository knownCampfire({CampfireGame? game}) {
  final repository = FakeCampfireRepository()
    ..solved = [DateTime(2026, 12, 28), DateTime(2026, 12, 30)];
  if (game != null) repository.games[game.puzzleId] = game;
  return repository;
}

Finder campfireSquare(int cell) => find.byKey(ValueKey('campfire-$cell'));
