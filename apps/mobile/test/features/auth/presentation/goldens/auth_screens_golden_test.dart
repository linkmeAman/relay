import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';

import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of the signed-out screens (UID-040).
void main() {
  screenGoldens({
    'welcome': const ScreenScene(signedIn: false),
    'sign_in': const ScreenScene(
      signedIn: false,
      location: AppRoutes.signIn,
      views: criticalFieldViews,
    ),
    'sign_up': const ScreenScene(
      signedIn: false,
      location: AppRoutes.signUp,
      views: criticalFieldViews,
    ),
    'forgot_password': const ScreenScene(
      signedIn: false,
      location: AppRoutes.forgotPassword,
      views: criticalFieldViews,
    ),
    'reset_password': const ScreenScene(
      signedIn: false,
      location: '${AppRoutes.resetPassword}?email=meera@example.com',
      views: criticalFieldViews,
    ),
    'verify_email': const ScreenScene(
      signedIn: false,
      location: AppRoutes.verifyEmail,
      views: criticalFieldViews,
    ),
    // Sign-up after its three steps: the code and the password to choose.
    'code_entry': const ScreenScene(
      signedIn: false,
      location: AppRoutes.signUp,
      arrange: _signUpToCode,
      type: _typeHalfACode,
      views: criticalFieldViews,
    ),
  });
}

Future<void> _signUpToCode(WidgetTester tester) async {
  for (final (text, button) in [
    ('meera', 'Next'),
    ('meera@example.com', 'Next'),
    ('sample password', 'Create account'),
  ]) {
    await tester.enterText(find.byType(TextField), text);
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(FilledButton, button));
    await tester.pumpAndSettle();
  }
}

Future<void> _typeHalfACode(WidgetTester tester) =>
    tester.enterText(find.byType(TextField).first, '482');
