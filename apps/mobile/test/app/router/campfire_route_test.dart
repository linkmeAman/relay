import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/campfire_route.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/campfire/presentation/screens/campfire_screen.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/campfire_app.dart';
import '../../support/chat_fakes.dart';
import '../../support/fakes.dart';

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
            AppRoutes.campfireName,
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
}
