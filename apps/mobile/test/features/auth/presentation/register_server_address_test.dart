import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/register_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeAuthRepository auth, FakeSessionStore store) => [
  authRepositoryProvider.overrideWithValue(auth),
  sessionStoreProvider.overrideWithValue(store),
];

void main() {
  testWidgets('register shows the saved server address', (tester) async {
    final store = FakeSessionStore()..serverUrl = 'http://10.0.2.2:8080';
    await tester.pumpWidget(
      relayTestApp(
        const RegisterScreen(),
        overrides: overrides(FakeAuthRepository(), store),
      ),
    );
    await tester.pumpAndSettle();

    final field = tester.widget<TextField>(
      find.widgetWithText(TextField, 'Server address'),
    );
    expect(field.controller?.text, 'http://10.0.2.2:8080');
  });

  testWidgets('register saves the typed address and registers against it', (
    tester,
  ) async {
    final auth = FakeAuthRepository()
      ..failures['register'] = failure(RelayErrorCode.handleTaken);
    final store = FakeSessionStore();
    await tester.pumpWidget(
      relayTestApp(const RegisterScreen(), overrides: overrides(auth, store)),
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

    expect(store.serverUrl, 'http://192.168.1.20:8080');
    expect(auth.lastServerUrl, 'http://192.168.1.20:8080');
    expect(auth.registerCalls, 1);
  });
}
