import 'package:relay/app/router/routes.dart';

import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of Settings and Delete account (UID-040).
void main() {
  screenGoldens({
    'settings': const ScreenScene(location: AppRoutes.settings),
    'delete_account': const ScreenScene(
      location: AppRoutes.deleteAccount,
      views: criticalViews,
    ),
  });
}
