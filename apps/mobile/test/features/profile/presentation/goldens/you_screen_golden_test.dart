import 'package:relay/app/router/routes.dart';

import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of You (UID-040).
void main() {
  screenGoldens({
    'you': const ScreenScene(location: AppRoutes.you, views: criticalViews),
  });
}
