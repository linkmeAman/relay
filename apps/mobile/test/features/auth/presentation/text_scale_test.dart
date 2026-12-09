import 'package:flutter_riverpod/misc.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/check_email_screen.dart';
import 'package:relay/features/auth/presentation/screens/forgot_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/register_screen.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/restore_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

List<Override> overrides() => [
  authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
  sessionStoreProvider.overrideWithValue(FakeSessionStore()),
];

/// Every auth screen lays out at 200% text without overflow (UID-011).
void main() {
  final screens = <String, Widget>{
    'sign in': const SignInScreen(),
    'register': const RegisterScreen(),
    'check email': const CheckEmailScreen(email: 'alice@example.com'),
    'verify email': const VerifyEmailScreen(),
    'forgot password': const ForgotPasswordScreen(),
    'reset password': const ResetPasswordScreen(),
    'restore': const RestoreScreen(),
  };

  for (final entry in screens.entries) {
    testWidgets('${entry.key} fits at 200% text', (tester) async {
      tester.view.physicalSize = const Size(1080, 2400);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        relayTestApp(
          entry.value,
          overrides: overrides(),
          textScaler: doubleTextScaler,
        ),
      );
      await tester.pumpAndSettle();

      expect(tester.takeException(), isNull);
    });
  }
}
