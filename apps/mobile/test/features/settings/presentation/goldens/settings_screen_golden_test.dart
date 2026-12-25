import 'package:relay/app/router/routes.dart';

import '../../../../support/screen_goldens.dart';

/// Whole-screen pictures of Settings (UID-040).
void main() {
  screenGoldens({'settings': const ScreenScene(location: AppRoutes.settings)});
}
