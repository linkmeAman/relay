import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/app.dart';
import 'package:relay/features/account/data/account_repository.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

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

      expect(find.text('Signed in'), findsOneWidget);
      expect(find.text('user-1'), findsOneWidget);

      await tester.tap(find.byTooltip('Sign out'));
      await tester.pumpAndSettle();

      expect(find.text('Sign in'), findsWidgets);
      expect(store.session, isNull);
    },
  );
}
