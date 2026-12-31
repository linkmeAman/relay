import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/presentation/reminders_routes.dart';
import 'package:relay/features/reminders/presentation/screens/reminders_screen.dart';

import 'reminder_fakes.dart';

export 'reminder_fakes.dart';

/// The Reminders page on its route, or [home] in its place, with nothing else
/// of the app.
class ReminderApp {
  ReminderApp(
    this.repository, {
    FakeReminderAlerts? alerts,
    this.home,
    this.now,
  }) : alerts = alerts ?? FakeReminderAlerts();

  final FakeRemindersRepository repository;
  final FakeReminderAlerts alerts;
  final Widget? home;

  /// The time, [reminderToday] when null.
  DateTime? now;

  /// Whose phone it is, changed by [signIn].
  ReminderAccount _account = const ReminderAccountSignedIn('me');

  /// Another account signs in while the page stays.
  void signIn(WidgetTester tester, String id) {
    _account = ReminderAccountSignedIn(id);
    ProviderScope.containerOf(tester.element(find.byType(Navigator).first))
        .invalidate(reminderAccountProvider);
  }

  /// The chats that were opened.
  final List<String> opened = [];

  late final GoRouter router = GoRouter(
    initialLocation: RemindersRoutes.path,
    routes: [
      GoRoute(
        path: RemindersRoutes.path,
        name: RemindersRoutes.name,
        builder: (_, state) =>
            home ??
            RemindersScreen(
              openId: state.uri.queryParameters[RemindersRoutes.openParam],
            ),
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        builder: (_, state) {
          opened.add(state.pathParameters[AppRoutes.conversationIdParam]!);
          return const Scaffold();
        },
      ),
    ],
  );

  Future<void> pump(
    WidgetTester tester, {
    String? open,
    Size size = const Size(360, 640),
    double textScale = 1,
    RelayLook look = RelayLook.fresh,
    TextDirection? direction,
    bool settle = true,
  }) async {
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    addTearDown(router.dispose);
    if (open != null) {
      router.goNamed(
        RemindersRoutes.name,
        queryParameters: {RemindersRoutes.openParam: open},
      );
    }
    await tester.pumpWidget(
      ProviderScope(
        overrides: reminderOverrides(
          repository,
          alerts: alerts,
          clock: () => now ?? reminderToday,
          account: () => _account,
        ),
        child: MaterialApp.router(
          theme: AppTheme.forLook(look),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, inner) {
            final page = MediaQuery(
              data: MediaQuery.of(context).copyWith(
                textScaler: TextScaler.linear(textScale),
                alwaysUse24HourFormat: true,
                disableAnimations: true,
              ),
              child: inner!,
            );
            return direction == null
                ? page
                : Directionality(textDirection: direction, child: page);
          },
          routerConfig: router,
        ),
      ),
    );
    settle ? await tester.pumpAndSettle() : await tester.pump();
  }
}

/// The phone sleeps until [now] and Relay is opened again. The timers of the
/// app stood still meanwhile.
Future<void> wakeReminders(
  WidgetTester tester,
  ReminderApp app,
  DateTime now,
) async {
  const down = [
    AppLifecycleState.inactive,
    AppLifecycleState.hidden,
    AppLifecycleState.paused,
  ];
  down.forEach(tester.binding.handleAppLifecycleStateChanged);
  app.now = now;
  [
    ...down.reversed.skip(1),
    AppLifecycleState.resumed,
  ].forEach(tester.binding.handleAppLifecycleStateChanged);
  await tester.pumpAndSettle();
}

/// Taps the last widget with [text], scrolled into view.
Future<void> tapReminderText(WidgetTester tester, String text) =>
    _tap(tester, find.text(text).last);

/// Taps the first button with [text]; "Done" is also a heading.
Future<void> tapReminderButton(WidgetTester tester, String text) =>
    _tap(tester, find.widgetWithText(RelayButton, text).first);

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}
