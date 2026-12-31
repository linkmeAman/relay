import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/together/phone_reminder_alerts.dart';
import 'package:relay/app/together/reminder_alert_link.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/data/reminders_repository.dart';
import 'package:relay/services/reminders/reminder_alarms.dart' as phone;
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/reminder_fakes.dart';

class _Session extends SessionController {
  @override
  SessionState build() => const SessionState(status: SessionStatus.unknown);

  void signIn(String user) => state = SessionState(
    status: SessionStatus.signedIn,
    identity: SessionIdentity(
      userId: user,
      deviceId: 'd',
      sessionId: 's',
      serverUrl: 'https://relay.test',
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
    return id;
  }

  @override
  Stream<String> get opened => _opened.stream;
}

void main() {
  late _Alarms alarms;
  late ProviderContainer container;

  Future<_Session> start(WidgetTester tester, {bool on = true}) async {
    final router = GoRouter(
      routes: [
        GoRoute(path: '/', builder: (_, _) => const Text('home')),
        GoRoute(
          path: AppRoutes.reminders,
          name: AppRoutes.remindersName,
          builder: (_, state) => Text('open ${state.uri.queryParameters}'),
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
          ]),
        ),
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(routerConfig: router),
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

    session.signIn('u-1');
    await tester.pumpAndSettle();
    expect(find.text('open {open: a}'), findsOneWidget);
  });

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
