import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/features/auth/application/session_state.dart';

void main() {
  const path = '/campfire/d-2026-12-31';
  for (final status in [SessionStatus.signedOut, SessionStatus.restoreFailed]) {
    test('guest puzzle access for $status', () {
      String? redirect(
        String location, {
        bool guest = true,
        bool update = false,
      }) => appRedirect(
        status: status,
        updateRequired: update,
        uri: Uri.parse(location),
        guest: guest,
      );
      final fallback = status == SessionStatus.signedOut
          ? AppRoutes.welcome
          : AppRoutes.restore;
      expect(redirect(path), isNull);
      expect(redirect('$path?from=link#board'), path);
      expect(redirect(path, guest: false), fallback);
      expect(redirect('/campfire/d-2026-02-31'), fallback);
      expect(redirect('/campfire/d-2025-12-31'), fallback);
      expect(redirect('/campfire/d-2200-01-01'), fallback);
      expect(redirect('/campfire/p-0-6'), fallback);
      expect(redirect('/campfire/p-01-6'), fallback);
      expect(redirect('/campfire/p-1-7/more'), fallback);
      expect(redirect('/conversations/123'), fallback);
      expect(redirect(path, update: true), AppRoutes.updateRequired);
    });
  }
}
