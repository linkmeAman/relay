import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/login_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/fakes.dart';
import '../../support/pump.dart';

void main() {
  List<Override> overrides(FakeAuthRepository auth, FakeSessionStore store) => [
        authRepositoryProvider.overrideWithValue(auth),
        sessionStoreProvider.overrideWithValue(store),
      ];

  testWidgets('login shows the form with the default server address',
      (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const LoginScreen(),
        overrides: overrides(FakeAuthRepository(), FakeSessionStore()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Sign in'), findsWidgets);
    expect(find.text(SecureSessionStore.defaultServerUrl), findsOneWidget);
    expect(find.text('Handle'), findsOneWidget);
    expect(find.text('Password'), findsOneWidget);
  });

  testWidgets('login busy state shows a spinner', (tester) async {
    final auth = FakeAuthRepository()..loginGate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(
        const LoginScreen(),
        overrides: overrides(auth, FakeSessionStore()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
    await tester.enterText(
      find.widgetWithText(TextField, 'Password'),
      'password123',
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
    await tester.pump();

    expect(find.byType(CircularProgressIndicator), findsOneWidget);

    auth.loginGate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('login invalid_credentials shows mapped text', (tester) async {
    final auth = FakeAuthRepository()
      ..failures['login'] = failure(RelayErrorCode.invalidCredentials);
    await tester.pumpWidget(
      relayTestApp(
        const LoginScreen(),
        overrides: overrides(auth, FakeSessionStore()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
    await tester.enterText(
      find.widgetWithText(TextField, 'Password'),
      'wrong-password',
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
    await tester.pumpAndSettle();

    expect(find.text('Wrong handle or password.'), findsOneWidget);
  });

  testWidgets('login empty submit shows a validation message', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const LoginScreen(),
        overrides: overrides(FakeAuthRepository(), FakeSessionStore()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
    await tester.pumpAndSettle();

    expect(
      find.text('Enter the server address, your handle and your password.'),
      findsOneWidget,
    );
  });

  testWidgets('login success stores the session', (tester) async {
    final auth = FakeAuthRepository();
    final store = FakeSessionStore();
    await tester.pumpWidget(
      relayTestApp(
        const LoginScreen(),
        overrides: overrides(auth, store),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(find.widgetWithText(TextField, 'Handle'), 'alice');
    await tester.enterText(
      find.widgetWithText(TextField, 'Password'),
      'password123',
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
    await tester.pumpAndSettle();

    expect(store.session?.userId, 'user-1');
    expect(auth.loginCalls, 1);
  });
}
