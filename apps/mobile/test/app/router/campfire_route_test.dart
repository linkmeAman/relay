import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/campfire_route.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/app/together/together_extras.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/campfire/application/campfire_providers.dart';
import 'package:relay/features/campfire/data/campfire_repository.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/presentation/campfire_routes.dart';
import 'package:relay/features/campfire/presentation/screens/campfire_screen.dart';
import 'package:relay/features/campfire/presentation/widgets/camp_square.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_tile.dart';
import 'package:relay/features/campfire/presentation/widgets/fireside_sheet.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/chat_extras.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/campfire_app.dart';
import '../../support/chat_fakes.dart';
import '../../support/fakes.dart';
import '../../support/fireside_fakes.dart';

const _path = '/campfire/$campfireDailyId';

String? _redirect(SessionStatus status, String path, {bool taste = false}) =>
    appRedirect(
      status: status,
      updateRequired: false,
      uri: Uri.parse(path),
      taste: taste,
    );

void main() {
  test('only one puzzle ID may follow /campfire', () {
    expect(isCampfirePath(_path), isTrue);
    for (final path in ['/campfire', '/campfire/', '$_path/more', '/x$_path']) {
      expect(isCampfirePath(path), isFalse, reason: path);
    }
  });

  test('only a signed-in person gets to a puzzle', () {
    for (final taste in [true, false]) {
      expect(_redirect(SessionStatus.signedIn, _path, taste: taste), isNull);
      expect(
        _redirect(SessionStatus.signedOut, _path, taste: taste),
        AppRoutes.welcome,
      );
      expect(
        _redirect(SessionStatus.unknown, _path, taste: taste),
        AppRoutes.boot,
      );
      expect(
        _redirect(SessionStatus.signedIn, '/campfire', taste: taste),
        AppRoutes.chats,
      );
    }
  });

  for (final taste in [true, false]) {
    testWidgets('lies over the whole app, and signing out closes it, '
        '${taste ? 'with' : 'without'} Memes', (tester) async {
      final container = ProviderContainer(
        overrides: [
          tasteSwitchProvider.overrideWithValue(taste),
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(
            FakeSessionStore()
              ..serverUrl = 'http://127.0.0.1:8080'
              ..session = sampleSession(),
          ),
          chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
          ...campfireOverrides(knownCampfire(), elapsed: () => Duration.zero),
        ],
      );
      addTearDown(container.dispose);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: const RelayApp(),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(RelayNavBar), taste ? findsOneWidget : findsNothing);

      final router = container.read(appRouterProvider);
      router
          .pushNamed(
            CampfireRoutes.name,
            pathParameters: {'puzzleId': campfireDailyId},
          )
          .ignore();
      await tester.pumpAndSettle();
      expect(find.byType(CampfireScreen), findsOneWidget);
      expect(find.byType(RelayNavBar), findsNothing);

      await container.read(sessionControllerProvider.notifier).logout();
      await tester.pumpAndSettle();
      expect(find.byType(CampfireScreen), findsNothing);
      expect(router.state.uri.path, AppRoutes.welcome);
    });
  }

  for (final overlay in ['clear', 'share', 'fireside']) {
    testWidgets('signing out closes the $overlay overlay', (tester) async {
      final game = overlay == 'share'
          ? solvedCampfireGame()
          : campfireGame(marks: [1, 2, 3, 4]);
      final container = ProviderContainer(
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(
            FakeSessionStore()
              ..serverUrl = 'http://127.0.0.1:8080'
              ..session = sampleSession(),
          ),
          chatRepositoryProvider.overrideWithValue(
            FakeChatRepository()..conversations = [conversation()],
          ),
          chatExtrasProvider.overrideWithValue(
            const TogetherExtras(reminders: false),
          ),
          ...campfireOverrides(
            knownCampfire(game: game),
            picker: FakeCampfireChatPicker(),
            elapsed: () => Duration.zero,
          ),
          ...firesideOverrides(FakeFiresideRepository(), includeClock: false),
        ],
      );
      addTearDown(container.dispose);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: const RelayApp(),
        ),
      );
      await tester.pumpAndSettle();
      final router = container.read(appRouterProvider);
      if (overlay == 'fireside') {
        router.go('/conversations/c-1');
        await tester.pumpAndSettle();
        await tester.tap(find.byTooltip('Add'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Fireside question'));
        await tester.pumpAndSettle();
        expect(find.byType(FiresideSheet), findsOneWidget);
      } else {
        router.push(_path).ignore();
        await tester.pumpAndSettle();
        await tester.tap(
          find.text(overlay == 'clear' ? 'Clear' : 'Share in a chat'),
        );
        await tester.pumpAndSettle();
        if (overlay == 'clear') {
          expect(find.text('Clear the board?'), findsOneWidget);
          expect(find.byType(AlertDialog), findsOneWidget);
        } else {
          expect(find.byType(BottomSheet), findsOneWidget);
          expect(find.text('@sam'), findsOneWidget);
        }
      }
      await container.read(sessionControllerProvider.notifier).logout();
      await tester.pumpAndSettle();
      expect(router.state.uri.path, AppRoutes.welcome);
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(find.byType(CampfireScreen), findsNothing);
      expect(find.byType(ConversationScreen), findsNothing);
      expect(find.byType(AlertDialog), findsNothing);
      expect(find.byType(BottomSheet), findsNothing);
      expect(find.byType(FiresideSheet), findsNothing);
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('another account sees only its own tile and open puzzle', (
    tester,
  ) async {
    final first = knownCampfire(
      game: campfireGame(marks: [1], active: const Duration(seconds: 11)),
    );
    final second = knownCampfire(
      game: campfireGame(fires: [2], active: const Duration(seconds: 22)),
    )..gate = Completer<void>();
    final auth = FakeAuthRepository();
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(
          FakeSessionStore()
            ..serverUrl = 'http://127.0.0.1:8080'
            ..session = sampleSession(),
        ),
        chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
        chatExtrasProvider.overrideWithValue(
          const TogetherExtras(reminders: false),
        ),
        campfireRepositoryProvider.overrideWith((ref) {
          final user = ref.watch(
            sessionControllerProvider.select((s) => s.identity?.userId),
          );
          return user == 'user-2' ? second : first;
        }),
        campfireClockProvider.overrideWithValue(() => campfireDay),
        campfireElapsedProvider.overrideWithValue(() => Duration.zero),
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    await tester.pumpAndSettle();
    expect(find.byType(CampfireTile), findsOneWidget);
    expect(find.text('Keep going, 0:11'), findsOneWidget);
    final router = container.read(appRouterProvider);
    router.push(_path).ignore();
    await tester.pumpAndSettle();
    CampSquare square(int cell) => tester.widget<CampSquare>(
      find.descendant(
        of: campfireSquare(cell),
        matching: find.byType(CampSquare),
      ),
    );
    expect(square(1).cell, FireCell.mark);
    final session = container.read(sessionControllerProvider.notifier);
    await session.logout();
    await tester.pumpAndSettle();
    auth.loginResult = const StoredSession(
      userId: 'user-2',
      deviceId: 'device-2',
      sessionId: 'session-2',
      refreshToken: 'refresh-token-456',
      serverUrl: 'http://127.0.0.1:8080',
    );
    expect(
      await session.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'bob',
        password: 'password123',
      ),
      isTrue,
    );
    await tester.pumpAndSettle();
    expect(find.byType(CampfireTile), findsOneWidget);
    expect(find.text('Keep going, 0:11'), findsNothing);
    expect(find.text("Today's puzzle"), findsOneWidget);
    router.push(_path).ignore();
    // The loading sign turns as long as the game is held back.
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(CampfireScreen), findsOneWidget);
    expect(find.byType(CampSquare), findsNothing);
    expect(find.text('0:11'), findsNothing);
    second.gate!.complete();
    await tester.pumpAndSettle();
    expect(square(1).cell, FireCell.empty);
    expect(square(2).cell, FireCell.fire);
    expect(find.text('0:22'), findsOneWidget);
    router.pop();
    await tester.pumpAndSettle();
    expect(find.text('Keep going, 0:22'), findsOneWidget);
    expect(find.text('Keep going, 0:11'), findsNothing);
    expect(tester.takeException(), isNull);
  });
}
