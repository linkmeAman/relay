import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/restore_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

/// Holds the reads of the session until the test lets them go.
class _SlowStore extends FakeSessionStore {
  Completer<void>? gate;
  int reads = 0;
  bool failRead = false;

  @override
  Future<StoredSession?> readSession() async {
    reads += 1;
    await gate?.future;
    if (failRead) throw StateError('storage unavailable');
    return super.readSession();
  }
}

class _RetrySession extends SessionController {
  @override
  SessionState build() => const SessionState(
    status: SessionStatus.restoreFailed,
    failure: RelayFailure(RelayErrorCode.network),
  );
}

/// Counts restore calls; top-level because notifiers keep no public fields.
int _restores = 0;

class _Failed extends SessionController {
  _Failed(this.failure);

  final RelayFailure failure;

  @override
  SessionState build() =>
      SessionState(status: SessionStatus.restoreFailed, failure: failure);

  @override
  Future<void> restore() async => _restores += 1;
}

void main() {
  late FakeAuthRepository auth;
  late _SlowStore store;
  late _Failed session;

  Future<void> pump(
    WidgetTester tester, {
    RelayFailure failure = const RelayFailure(RelayErrorCode.network),
    TextScaler textScaler = TextScaler.noScaling,
  }) async {
    auth = FakeAuthRepository();
    store = _SlowStore()
      ..serverUrl = 'http://192.168.1.20:8080'
      ..session = sampleSession(serverUrl: 'http://192.168.1.20:8080');
    session = _Failed(failure);
    _restores = 0;
    await tester.pumpWidget(
      relayTestApp(
        const RestoreScreen(),
        overrides: [
          authRepositoryProvider.overrideWithValue(auth),
          sessionStoreProvider.overrideWithValue(store),
          sessionControllerProvider.overrideWith(() => session),
        ],
        textScaler: textScaler,
      ),
    );
    await tester.pumpAndSettle();
  }

  testWidgets('network names the saved server and offers try again', (
    tester,
  ) async {
    await pump(tester);

    expect(find.text("Couldn't reach your account"), findsOneWidget);
    expect(
      find.text(
        "Can't reach the server at http://192.168.1.20:8080. "
        "Check the address and that you're on the same Wi-Fi.",
      ),
      findsOneWidget,
    );
    expect(find.textContaining('Server:'), findsNothing);

    await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
    await tester.pump();
    expect(_restores, 1);
  });

  testWidgets('another failure shows its mapped text', (tester) async {
    await pump(tester, failure: const RelayFailure(RelayErrorCode.storage));

    expect(
      find.text("Your local data couldn't be opened. Try again."),
      findsOneWidget,
    );
  });

  testWidgets('retry is busy during storage and recovers from a read failure', (
    tester,
  ) async {
    final retryStore = _SlowStore()..gate = Completer<void>();
    final retrySession = _RetrySession();
    await tester.pumpWidget(
      relayTestApp(
        const RestoreScreen(),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(retryStore),
          sessionControllerProvider.overrideWith(() => retrySession),
        ],
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
    await tester.pump();
    expect(
      tester.widget<RelayButton>(find.byType(RelayButton).first).loading,
      isTrue,
    );
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    unawaited(retrySession.restore());
    await tester.pump();
    expect(retryStore.reads, 1);
    retryStore.failRead = true;
    retryStore.gate!.complete();
    await tester.pumpAndSettle();
    expect(
      find.text("Your local data couldn't be opened. Try again."),
      findsOneWidget,
    );
    expect(find.widgetWithText(FilledButton, 'Try again'), findsOneWidget);

    retryStore
      ..failRead = false
      ..gate = Completer<void>();
    await tester.tap(find.widgetWithText(FilledButton, 'Try again'));
    await tester.pump();
    // The reason stays until the read has an answer.
    expect(
      find.text("Your local data couldn't be opened. Try again."),
      findsOneWidget,
    );
    retryStore.gate!.complete();
    await tester.pumpAndSettle();
    expect(retryStore.reads, 2);
    final container = ProviderScope.containerOf(
      tester.element(find.byType(RestoreScreen)),
    );
    expect(
      container.read(sessionControllerProvider).status,
      SessionStatus.signedOut,
    );
  });

  testWidgets('sign out asks first and keeps the session on cancel', (
    tester,
  ) async {
    await pump(tester);

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.text('Sign out of this device?'), findsOneWidget);
    expect(
      find.text(
        "You'll need your username and password to sign back in. "
        'Unsent text on this phone is removed.',
      ),
      findsOneWidget,
    );
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(store.session, isNotNull);
  });

  testWidgets('confirmed sign out clears the session even offline', (
    tester,
  ) async {
    await pump(tester);
    auth.failures['logout'] = failure(RelayErrorCode.network);

    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.text('Sign out'),
      ),
    );
    await tester.pumpAndSettle();

    expect(store.session, isNull);
    expect(store.clearCalls, 1);
  });

  testWidgets('neither button works while a confirmed sign out runs', (
    tester,
  ) async {
    await pump(tester);
    final gate = store.gate = Completer<void>();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.text('Sign out'),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(AlertDialog), findsNothing);

    await tester.tap(find.byType(FilledButton), warnIfMissed: false);
    await tester.tap(find.text('Sign out'), warnIfMissed: false);
    await tester.pump(const Duration(seconds: 1));
    expect(_restores, 0);
    expect(find.byType(AlertDialog), findsNothing);

    gate.complete();
    await tester.pumpAndSettle();
    expect(store.session, isNull);
  });

  testWidgets('restore fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await pump(tester, textScaler: doubleTextScaler);

    expect(tester.takeException(), isNull);
  });
}
