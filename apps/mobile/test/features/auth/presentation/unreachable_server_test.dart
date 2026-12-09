import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/login_screen.dart';
import 'package:relay/features/auth/presentation/screens/register_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeAuthRepository auth, FakeSessionStore store) => [
  authRepositoryProvider.overrideWithValue(auth),
  sessionStoreProvider.overrideWithValue(store),
];

const String unreachableAtPhone =
    "Can't reach the server at http://192.168.1.20:8080. "
    "Check the address and that you're on the same Wi-Fi.";

void main() {
  testWidgets('login names the typed address when the server is unreachable', (
    tester,
  ) async {
    final auth = FakeAuthRepository()
      ..failures['login'] = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(
        const LoginScreen(),
        overrides: overrides(auth, FakeSessionStore()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Server'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Server address'),
      'http://192.168.1.20:8080',
    );
    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
    await tester.enterText(
      find.widgetWithText(TextField, 'Password'),
      'password123',
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
    await tester.pumpAndSettle();

    expect(find.text(unreachableAtPhone), findsOneWidget);
  });

  testWidgets(
    'register names the typed address when the server is unreachable',
    (tester) async {
      final auth = FakeAuthRepository()
        ..failures['register'] = failure(RelayErrorCode.network);
      await tester.pumpWidget(
        relayTestApp(
          const RegisterScreen(),
          overrides: overrides(auth, FakeSessionStore()),
        ),
      );
      await tester.pumpAndSettle();

      await tester.enterText(
        find.widgetWithText(TextField, 'Server address'),
        'http://192.168.1.20:8080',
      );
      await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
      await tester.enterText(
        find.widgetWithText(TextField, 'Email'),
        'alice@example.com',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Password'),
        'password123',
      );
      await tester.enterText(
        find.widgetWithText(TextField, 'Confirm password'),
        'password123',
      );
      await tester.tap(find.widgetWithText(FilledButton, 'Create account'));
      await tester.pumpAndSettle();

      expect(find.text(unreachableAtPhone), findsOneWidget);
    },
  );

  testWidgets('verify email names the saved address when unreachable', (
    tester,
  ) async {
    final auth = FakeAuthRepository()
      ..failures['verify'] = failure(RelayErrorCode.network);
    final store = FakeSessionStore()..serverUrl = 'http://192.168.1.20:8080';
    await tester.pumpWidget(
      relayTestApp(
        const VerifyEmailScreen(),
        overrides: overrides(auth, store),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(
      find.widgetWithText(TextField, 'Email'),
      'alice@example.com',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'Verification code'),
      '483920',
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Verify'));
    await tester.pumpAndSettle();

    expect(find.text(unreachableAtPhone), findsOneWidget);
  });
}
