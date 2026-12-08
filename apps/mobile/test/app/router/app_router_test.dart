import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/app.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/settings/data/account_repository.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/engine/engine_service.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../services/engine/engine_service_test.dart';
import '../../support/fakes.dart';

void main() {
  testWidgets('signed-out user stays on login', (tester) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          accountRepositoryProvider.overrideWithValue(FakeAccountRepository()),
          sessionStoreProvider.overrideWithValue(FakeSessionStore()),
        ],
        child: const RelayApp(),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Sign in'), findsWidgets);
    expect(find.text('Devices'), findsNothing);
  });

  testWidgets(
    'restored session redirects to home and sign out returns to login',
    (tester) async {
      final store = FakeSessionStore()..session = sampleSession();
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
            accountRepositoryProvider.overrideWithValue(
              FakeAccountRepository(),
            ),
            sessionStoreProvider.overrideWithValue(store),
          ],
          child: const RelayApp(),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('Settings'));
      await tester.pumpAndSettle();
      expect(find.text('Signed in'), findsOneWidget);
      await tester.tap(find.text('Technical details'));
      await tester.pumpAndSettle();
      expect(find.text('user-1'), findsOneWidget);

      await tester.ensureVisible(find.text('Sign out'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();
      expect(find.text('Sign out?'), findsOneWidget);
      await tester.tap(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.widgetWithText(TextButton, 'Sign out'),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Sign in'), findsWidgets);
      expect(store.session, isNull);
    },
  );

  testWidgets('transient restore error shows retry UI and recovers on retry', (
    tester,
  ) async {
    final auth = FakeAuthRepository()
      ..failures['restore'] = failure(RelayErrorCode.network);
    final store = FakeSessionStore()..session = sampleSession();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          accountRepositoryProvider.overrideWithValue(FakeAccountRepository()),
          sessionStoreProvider.overrideWithValue(store),
        ],
        child: const RelayApp(),
      ),
    );
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.widgetWithText(FilledButton, 'Retry'), findsOneWidget);
    expect(store.session, isNotNull);

    auth.failures.remove('restore');
    await tester.tap(find.widgetWithText(FilledButton, 'Retry'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    expect(find.text('Signed in'), findsOneWidget);
  });

  testWidgets('app lifecycle pause and resume notify engine service', (
    tester,
  ) async {
    final bridge = FakeEngineBridge();
    final store = FakeSessionStore();
    final engine = EngineService(
      bridge: bridge,
      sessionStore: store,
      platform: 'android',
    );
    addTearDown(engine.dispose);
    await engine.ensureStarted();

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          accountRepositoryProvider.overrideWithValue(FakeAccountRepository()),
          sessionStoreProvider.overrideWithValue(store),
          engineServiceProvider.overrideWithValue(engine),
        ],
        child: const RelayApp(),
      ),
    );
    await tester.pumpAndSettle();

    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);

    expect(bridge.calls, containsAllInOrder(['pause', 'resume']));
  });
}
