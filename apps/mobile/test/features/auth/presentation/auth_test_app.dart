import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';

/// Builds the screen under test for a route.
typedef AuthScreenBuilder = Widget Function(GoRouterState state);

/// A router over the auth routes with stubs for every route but [screens],
/// opened at [location] on top of Welcome, plus recorded haptics.
class AuthTestApp {
  AuthTestApp({FakeAuthRepository? auth, String? serverUrl})
    : auth = auth ?? FakeAuthRepository(),
      store = FakeSessionStore()
        ..serverUrl = serverUrl ?? 'http://192.168.1.20:8080';

  final FakeAuthRepository auth;
  final FakeSessionStore store;
  final haptics = <String>[];
  late final GoRouter router;

  static const _names = {
    AppRoutes.signIn: AppRoutes.signInName,
    AppRoutes.signUp: AppRoutes.signUpName,
    AppRoutes.verifyEmail: AppRoutes.verifyEmailName,
    AppRoutes.forgotPassword: AppRoutes.forgotPasswordName,
    AppRoutes.resetPassword: AppRoutes.resetPasswordName,
  };

  Future<void> pump(
    WidgetTester tester, {
    required Map<String, AuthScreenBuilder> screens,
    required String location,
    TextScaler textScaler = TextScaler.noScaling,
    ThemeMode themeMode = ThemeMode.light,
    // The code field's caret blinks while focused, so tests run with
    // reduced motion to let pumpAndSettle finish.
    bool disableAnimations = true,
  }) async {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'HapticFeedback.vibrate') {
          haptics.add(call.arguments as String);
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    router = GoRouter(
      initialLocation: AppRoutes.welcome,
      routes: [
        GoRoute(
          path: AppRoutes.welcome,
          name: AppRoutes.welcomeName,
          builder: (context, state) => const Scaffold(body: Text('welcome')),
        ),
        for (final MapEntry(key: path, value: name) in _names.entries)
          GoRoute(
            path: path,
            name: name,
            builder: (context, state) =>
                screens[path]?.call(state) ??
                Scaffold(body: Text('$name route')),
          ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
        ],
        child: MaterialApp.router(
          theme: AppTheme.forLook(RelayLook.fresh),
          darkTheme: AppTheme.forLook(RelayLook.pop),
          themeMode: themeMode,
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context).copyWith(
              textScaler: textScaler,
              disableAnimations: disableAnimations,
            ),
            child: child!,
          ),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();
    router.push(location);
    await tester.pumpAndSettle();
  }

  String get location => router.state.uri.toString();
}

Finder authField(String label) => find.widgetWithText(TextField, label);

Finder authCta(String label) => find.widgetWithText(FilledButton, label);

Finder get authCodeInput => find.descendant(
  of: find.byType(RelayCodeField),
  matching: find.byType(TextField),
);

/// What to do when no code comes, on every page with a code.
const String authCodeHelp =
    'No code? Check your spam folder or request a new one.';

/// The copy both verification screens show (ADR-051).
const String choosePasswordNote =
    'Choose the password you will use to sign in. This replaces any password '
    'entered before email verification.';
const String handleNotSecuredNote =
    'Your username is secured only after verification.';
const String verifyHandleTakenText =
    'That username is taken. Choose another; your password will be set when '
    'verification succeeds.';

/// Taps [finder] after scrolling it into view.
Future<void> authTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

/// The `shouldSave` argument of every finished autofill context so far.
List<Object?> finishedAutofill(WidgetTester tester) => [
  for (final call in tester.testTextInput.log)
    if (call.method == 'TextInput.finishAutofillContext') call.arguments,
];

const String unreachableAtPhone =
    "Can't reach the server at http://192.168.1.20:8080. "
    "Check the address and that you're on the same Wi-Fi.";
