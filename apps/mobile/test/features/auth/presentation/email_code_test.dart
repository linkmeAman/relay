import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides(FakeAuthRepository auth) => [
  authRepositoryProvider.overrideWithValue(auth),
  sessionStoreProvider.overrideWithValue(FakeSessionStore()),
];

void main() {
  testWidgets('verify email submits the typed email and six-digit code', (
    tester,
  ) async {
    final auth = FakeAuthRepository();
    await tester.pumpWidget(
      relayTestApp(const VerifyEmailScreen(), overrides: overrides(auth)),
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

    expect(auth.verifyCalls, 1);
    expect(auth.lastVerifyEmail, 'alice@example.com');
    expect(auth.lastVerifyCode, '483920');
    expect(find.text('Email verified. You can sign in now.'), findsOneWidget);
  });

  testWidgets('reset password submits the typed email and code', (
    tester,
  ) async {
    final auth = FakeAuthRepository();
    await tester.pumpWidget(
      relayTestApp(const ResetPasswordScreen(), overrides: overrides(auth)),
    );
    await tester.pumpAndSettle();

    await tester.enterText(
      find.widgetWithText(TextField, 'Email'),
      'alice@example.com',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'Reset code'),
      '720145',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'New password'),
      'password123',
    );
    await tester.enterText(
      find.widgetWithText(TextField, 'Confirm new password'),
      'password123',
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Set new password'));
    await tester.pumpAndSettle();

    expect(auth.lastResetEmail, 'alice@example.com');
    expect(auth.lastResetCode, '720145');
    expect(
      find.text('Password changed. Sign in with the new password.'),
      findsOneWidget,
    );
  });
}
