import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';

import '../../../support/pump.dart';

class _SignedOutSession extends SessionController {
  _SignedOutSession(this.initial);

  final SessionState initial;

  @override
  SessionState build() => initial;
}

Future<GoRouter> _pump(
  WidgetTester tester, {
  SessionState state = const SessionState(status: SessionStatus.signedOut),
}) async {
  final router = GoRouter(
    initialLocation: AppRoutes.welcome,
    routes: [
      GoRoute(
        path: AppRoutes.welcome,
        name: AppRoutes.welcomeName,
        builder: (context, state) => const WelcomeScreen(),
      ),
      GoRoute(
        path: AppRoutes.signUp,
        name: AppRoutes.signUpName,
        builder: (context, state) => const Text('sign-up route'),
      ),
      GoRoute(
        path: AppRoutes.signIn,
        name: AppRoutes.signInName,
        builder: (context, state) => const Text('sign-in route'),
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        sessionControllerProvider.overrideWith(() => _SignedOutSession(state)),
      ],
      child: MaterialApp.router(
        theme: AppTheme.light(),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

void main() {
  testWidgets('welcome shows its title and both ways in', (tester) async {
    await _pump(tester);

    expect(find.text('Pass it on.'), findsOneWidget);
    expect(find.text('Create account'), findsOneWidget);
    expect(find.text('I already have an account'), findsOneWidget);
  });

  testWidgets('create account opens sign-up over welcome', (tester) async {
    final router = await _pump(tester);

    await tester.tap(find.text('Create account'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.signUp);
    expect(router.canPop(), isTrue);
  });

  testWidgets('I already have an account opens sign-in over welcome', (
    tester,
  ) async {
    final router = await _pump(tester);

    await tester.tap(find.text('I already have an account'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.signIn);
    expect(router.canPop(), isTrue);
  });

  testWidgets('a remote sign-out shows the session failure', (tester) async {
    await _pump(
      tester,
      state: const SessionState(
        status: SessionStatus.signedOut,
        failure: RelayFailure(RelayErrorCode.unauthorized),
      ),
    );

    expect(find.text('Your session has ended. Sign in again.'), findsOneWidget);
  });

  testWidgets('welcome fits at 200% text', (tester) async {
    await tester.pumpWidget(
      relayTestApp(const WelcomeScreen(), textScaler: doubleTextScaler),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });
}
