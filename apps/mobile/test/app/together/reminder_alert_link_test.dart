import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/together/phone_reminder_alerts.dart';
import 'package:relay/app/together/reminder_alert_link.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/data/reminders_repository.dart';
import 'package:relay/features/reminders/presentation/reminders_routes.dart';
import 'package:relay/features/reminders/presentation/screens/reminders_screen.dart';
import 'package:relay/features/reminders/presentation/widgets/reminder_list_card.dart';
import 'package:relay/services/reminders/reminder_alarms.dart' as phone;
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/reminder_fakes.dart';

class _Session extends SessionController {
  @override
  SessionState build() => const SessionState(status: SessionStatus.unknown);

  void signIn(String user, {String server = 'https://relay.test'}) =>
      state = SessionState(
        status: SessionStatus.signedIn,
        identity: SessionIdentity(
          userId: user,
          deviceId: 'd',
          sessionId: 's',
          serverUrl: server,
        ),
      );

  void signOut() => state = const SessionState(status: SessionStatus.signedOut);

  void fail() =>
      state = const SessionState(status: SessionStatus.restoreFailed);
}

class _Alarms implements phone.ReminderAlarms {
  final List<String> calls = [];
  bool works = true;
  phone.ReminderPermission allowed = phone.ReminderPermission.ask;
  String? waiting;
  Completer<void>? takeGate;
  bool failTake = false;
  final _opened = StreamController<String>.broadcast();

  void tap(String id) => _opened.add(id);

  @override
  Future<bool> sync(String account, List<phone.ReminderAlarm> alarms) async {
    calls.add('sync $account ${[for (final each in alarms) each.id]}');
    return works;
  }

  @override
  Future<bool> clear() async {
    calls.add('clear');
    return works;
  }

  @override
  Future<phone.ReminderPermission> permission() async => allowed;

  @override
  Future<bool> requestPermission() async =>
      allowed == phone.ReminderPermission.granted;

  @override
  Future<bool> openSettings() async => true;

  @override
  Future<String?> takeOpened() async {
    final id = waiting;
    waiting = null;
    final gate = takeGate;
    takeGate = null;
    if (gate != null) await gate.future;
    if (failTake) throw StateError('take failed');
    return id;
  }

  @override
  Stream<String> get opened => _opened.stream;
}

void main() {
  late _Alarms alarms;
  late ProviderContainer container;

  Future<_Session> start(
    WidgetTester tester, {
    bool on = true,
    bool realPage = false,
  }) async {
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => Text(realPage ? 'Chats' : 'home'),
        ),
        GoRoute(
          path: AppRoutes.reminders,
          name: AppRoutes.remindersName,
          builder: (_, state) => realPage
              ? RemindersScreen(
                  openId: state.uri.queryParameters[RemindersRoutes.openParam],
                )
              : Text('open ${state.uri.queryParameters}'),
        ),
      ],
    );
    addTearDown(router.dispose);
    container = ProviderContainer(
      overrides: [
        appRouterProvider.overrideWithValue(router),
        sessionControllerProvider.overrideWith(_Session.new),
        remindersOnProvider.overrideWithValue(on),
        phone.reminderAlarmsProvider.overrideWithValue(alarms),
        reminderAlertsProvider.overrideWithValue(PhoneReminderAlerts(alarms)),
        reminderAccountProvider.overrideWith(
          (ref) => ref.watch(sessionReminderAccountProvider),
        ),
        remindersRepositoryProvider.overrideWithValue(
          FakeRemindersRepository([
            reminder('a', dueAt: DateTime.now().add(const Duration(days: 1))),
            if (realPage)
              reminder('b', dueAt: DateTime.now().add(const Duration(days: 1))),
          ]),
        ),
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          routerConfig: router,
        ),
      ),
    );
    final link = container.listen(reminderAlertLinkProvider, (_, _) {});
    addTearDown(link.close);
    await tester.pumpAndSettle();
    return container.read(sessionControllerProvider.notifier) as _Session;
  }

  setUp(() => alarms = _Alarms());

  testWidgets('alarms follow the account', (tester) async {
    final session = await start(tester);
    expect(alarms.calls, isEmpty, reason: 'the session is not known yet');

    session.fail();
    await tester.pumpAndSettle();
    expect(alarms.calls, isEmpty, reason: 'offline must not lose alarms');

    session.signIn('u-1');
    await tester.pumpAndSettle();
    expect(alarms.calls, ['sync https://relay.test u-1 [a]']);

    session.signOut();
    await tester.pumpAndSettle();
    expect(alarms.calls.last, 'clear');
  });

  testWidgets('a tap that started the app waits for the sign-in', (
    tester,
  ) async {
    alarms.waiting = 'a';
    final session = await start(tester);
    expect(find.text('home'), findsOneWidget);
    expect(alarms.waiting, 'a');

    session.fail();
    await tester.pumpAndSettle();
    expect(alarms.waiting, 'a');
    session.signIn('u-1');
    await tester.pumpAndSettle();
    expect(find.text('open {open: a}'), findsOneWidget);
  });

  testWidgets('a signed-out session discards a waiting tap', (tester) async {
    alarms.waiting = 'a';
    final session = await start(tester);
    session.signOut();
    await tester.pumpAndSettle();
    expect(alarms.waiting, isNull);
    session.signIn('u-2');
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);
    expect(find.text('open {open: a}'), findsNothing);
  });

  testWidgets('a failed discard is silent', (tester) async {
    final session = await start(tester);
    alarms.failTake = true;
    session.signOut();
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  for (final restoreFailed in [false, true]) {
    testWidgets('a tap queued after sign-out is discarded on sign-in '
        '(restore failed: $restoreFailed)', (tester) async {
      final session = await start(tester);
      session.signOut();
      await tester.pumpAndSettle();
      alarms.waiting = 'a';
      if (restoreFailed) {
        session.fail();
        await tester.pumpAndSettle();
      }
      session.signIn('u-2');
      await tester.pumpAndSettle();
      expect(alarms.waiting, isNull);
      expect(find.text('home'), findsOneWidget);
      expect(find.text('open {open: a}'), findsNothing);

      alarms.tap('a');
      await tester.pumpAndSettle();
      expect(find.text('open {open: a}'), findsOneWidget);
    });
  }

  testWidgets('sign-out during take prevents opening the tap', (tester) async {
    alarms.waiting = 'a';
    final session = await start(tester);
    final gate = Completer<void>();
    alarms.takeGate = gate;
    session.signIn('u-1');
    await tester.pump();
    session.signOut();
    await tester.pump();
    session.signIn('u-2');
    await tester.pump();
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);
    expect(find.text('open {open: a}'), findsNothing);
  });

  for (final (user, server) in [
    ('u-2', 'https://relay.test'),
    ('u-1', 'https://other.test'),
  ]) {
    testWidgets(
      'changing account during take prevents opening: $user $server',
      (tester) async {
        alarms.waiting = 'a';
        final session = await start(tester);
        final gate = Completer<void>();
        alarms.takeGate = gate;
        session.signIn('u-1');
        await tester.pump();
        session.signIn(user, server: server);
        await tester.pump();
        gate.complete();
        await tester.pumpAndSettle();
        expect(find.text('home'), findsOneWidget);
        expect(find.text('open {open: a}'), findsNothing);
      },
    );
  }

  testWidgets('a tap opens the list while the app runs, once', (tester) async {
    final session = await start(tester);
    session.signIn('u-1');
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);

    alarms.tap('a');
    await tester.pumpAndSettle();
    expect(find.text('open {open: a}'), findsOneWidget);

    session.signOut();
    await tester.pumpAndSettle();
    container.read(appRouterProvider).pop();
    await tester.pumpAndSettle();
    alarms.tap('a');
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);
  });

  testWidgets('a second alert replaces the reminders page', (tester) async {
    final session = await start(tester, realPage: true);
    session.signIn('u-1');
    await tester.pumpAndSettle();

    alarms.tap('a');
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<ReminderListCard>(
            find.ancestor(
              of: find.text('From your alert'),
              matching: find.byType(ReminderListCard),
            ),
          )
          .reminder
          .id,
      'a',
    );
    alarms.tap('b');
    await tester.pumpAndSettle();

    final marked = find.ancestor(
      of: find.text('From your alert'),
      matching: find.byType(ReminderListCard),
    );
    expect(tester.widget<ReminderListCard>(marked).reminder.id, 'b');
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Chats'), findsOneWidget);
  });

  testWidgets('nothing runs on phones without alarms', (tester) async {
    final session = await start(tester, on: false);
    session.signIn('u-1');
    await tester.pumpAndSettle();
    expect(alarms.calls, isEmpty);
  });

  test('a failure of the phone reaches the caller', () async {
    final alerts = PhoneReminderAlerts(alarms..works = false);
    await expectLater(alerts.sync('u', const []), throwsStateError);
    await expectLater(alerts.clear(), throwsStateError);
  });

  test('a refused question tells what is left', () async {
    final alerts = PhoneReminderAlerts(alarms);
    alarms.allowed = phone.ReminderPermission.blocked;
    expect(await alerts.requestPermission(), ReminderPermission.blocked);
    alarms.allowed = phone.ReminderPermission.granted;
    expect(await alerts.requestPermission(), ReminderPermission.granted);
  });
}
