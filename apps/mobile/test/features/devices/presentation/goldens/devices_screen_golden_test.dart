import 'package:relay/app/router/routes.dart';

import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of the devices list (UID-040).
void main() {
  screenGoldens({
    'devices': const ScreenScene(
      location: AppRoutes.devices,
      views: criticalViews,
    ),
  });
}
