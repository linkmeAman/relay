import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';

import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of Settings and Delete account (UID-040).
void main() {
  screenGoldens({
    'settings': const ScreenScene(
      location: AppRoutes.settings,
      views: criticalViews,
    ),
    'delete_account': ScreenScene(
      location: AppRoutes.deleteAccount,
      type: (tester) => tester.enterText(find.byType(TextField), 'password'),
      views: criticalFieldViews,
    ),
  });
}
