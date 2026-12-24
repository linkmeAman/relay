import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/widgets/server_chip.dart';
import 'package:relay/features/auth/presentation/widgets/server_sheet.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../../support/fakes.dart';
import '../../../../support/pump.dart';

/// A store whose saved-address read waits on [gate].
class _GatedServerStore extends FakeSessionStore {
  _GatedServerStore(this.gate) {
    serverUrl = 'http://192.168.1.46:8080';
  }

  final Completer<void> gate;

  @override
  Future<String?> readServerUrl() async {
    await gate.future;
    return serverUrl;
  }
}

/// A store whose saved-address read fails (cubic P2, server_sheet.dart:59).
class _ThrowingServerStore extends FakeSessionStore {
  @override
  Future<String?> readServerUrl() async =>
      throw StateError('store unavailable');
}

/// A store whose saved-address write fails (cubic P1, agy6 #1).
class _ThrowingWriteServerStore extends FakeSessionStore {
  @override
  Future<void> writeServerUrl(String value) async =>
      throw StateError('store write failed');
}

/// A session controller whose save can be made to fail.
class _Session extends SessionController {
  _Session(this.failure);

  final RelayFailure? failure;
  final saved = <String>[];

  Completer<void>? _saveGate;

  /// Holds the next save open, holding the sheet busy.
  Completer<void> holdNextSave() => _saveGate = Completer<void>();

  @override
  SessionState build() => const SessionState(
    status: SessionStatus.signedOut,
    serverConfigured: true,
  );

  @override
  Future<ServerSaveResult> saveServerUrl(String serverUrl) async {
    final failure = this.failure;
    if (failure != null) throw failure;
    final gate = _saveGate;
    if (gate != null) await gate.future;
    saved.add(serverUrl);
    return super.saveServerUrl(serverUrl);
  }
}

class _Host extends StatelessWidget {
  const _Host({required this.releaseMode, this.chipEnabled = true});

  final bool releaseMode;
  final bool chipEnabled;

  @override
  Widget build(BuildContext context) => Scaffold(
    body: Column(
      children: [
        ServerChip(releaseMode: releaseMode, enabled: chipEnabled),
        Builder(
          builder: (context) => TextButton(
            onPressed: () => showServerSheet(context, releaseMode: releaseMode),
            child: const Text('open'),
          ),
        ),
      ],
    ),
  );
}

void main() {
  late FakeSessionStore store;
  late _Session session;

  Future<void> pump(
    WidgetTester tester, {
    bool releaseMode = false,
    RelayFailure? failure,
    String? saved = 'http://192.168.1.46:8080',
  }) async {
    store = FakeSessionStore()..serverUrl = saved;
    session = _Session(failure);
    final overrides = <Override>[
      authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
      sessionStoreProvider.overrideWithValue(store),
      sessionControllerProvider.overrideWith(() => session),
    ];
    await tester.pumpWidget(
      relayTestApp(_Host(releaseMode: releaseMode), overrides: overrides),
    );
    await tester.pumpAndSettle();
  }

  Future<void> open(WidgetTester tester) async {
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
  }

  Finder field() => find.widgetWithText(TextField, 'Server address');

  Future<void> save(WidgetTester tester, String value) async {
    await tester.enterText(field(), value);
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
  }

  testWidgets('the sheet shows its copy prefilled with the saved address', (
    tester,
  ) async {
    await pump(tester);
    await open(tester);

    expect(find.text('Server'), findsOneWidget);
    expect(
      find.text(
        'Relay connects to the server you choose. Ask the person who runs '
        'your Relay server for its address.',
      ),
      findsOneWidget,
    );
    expect(
      tester.widget<TextField>(field()).controller?.text,
      'http://192.168.1.46:8080',
    );
    expect(tester.widget<TextField>(field()).keyboardType, TextInputType.url);
  });

  testWidgets('the keyboard does not correct the server address', (
    tester,
  ) async {
    await pump(tester);
    await open(tester);

    final editable = tester.widget<EditableText>(
      find.descendant(of: field(), matching: find.byType(EditableText)),
    );
    expect(editable.autocorrect, isFalse);
  });

  testWidgets('format errors are shown and nothing is saved', (tester) async {
    await pump(tester);
    await open(tester);

    for (final bad in ['relay.example.com', 'https://x.example.com/path']) {
      await save(tester, bad);
      expect(
        find.text('Enter an address like https://relay.example.com'),
        findsOneWidget,
        reason: bad,
      );
    }
    expect(session.saved, isEmpty);
  });

  testWidgets('release mode refuses http', (tester) async {
    await pump(tester, releaseMode: true);
    await open(tester);

    await save(tester, 'http://192.168.1.46:8080');

    expect(find.text('Use an https:// address.'), findsOneWidget);
    expect(session.saved, isEmpty);
  });

  testWidgets('debug mode accepts http', (tester) async {
    await pump(tester);
    await open(tester);

    await save(tester, ' http://10.0.0.5:8080/ ');

    expect(session.saved, ['http://10.0.0.5:8080']);
  });

  testWidgets('save success closes the sheet, snackbars and updates the chip', (
    tester,
  ) async {
    await pump(tester);
    expect(find.text('Server: 192.168.1.46:8080'), findsOneWidget);
    await open(tester);

    await save(tester, 'https://relay.example.com');

    expect(session.saved, ['https://relay.example.com']);
    expect(store.serverUrl, 'https://relay.example.com');
    expect(field(), findsNothing);
    expect(find.text('Server saved.'), findsOneWidget);
    expect(find.text('Server: relay.example.com'), findsOneWidget);
  });

  testWidgets('stored session shows a refusal and never reports saved', (
    tester,
  ) async {
    await pump(tester);
    store.session = sampleSession();
    await open(tester);
    await save(tester, 'https://relay.example.com');
    expect(find.text('Sign out before changing servers.'), findsOneWidget);
    expect(find.text('Server saved.'), findsNothing);
    expect(field(), findsOneWidget);
    expect(store.serverUrl, 'http://192.168.1.46:8080');
  });

  testWidgets('save failure shows the mapped text in the field', (
    tester,
  ) async {
    await pump(tester, failure: const RelayFailure(RelayErrorCode.network));
    await open(tester);

    await save(tester, 'https://relay.example.com');

    expect(
      find.text(
        "Can't reach the server at https://relay.example.com. "
        "Check the address and that you're on the same Wi-Fi.",
      ),
      findsOneWidget,
    );
    expect(field(), findsOneWidget);
    expect(find.text('Server saved.'), findsNothing);
  });

  testWidgets('the chip warns when no usable server is saved', (tester) async {
    await pump(tester, releaseMode: true);

    expect(find.text('Set server'), findsOneWidget);
    expect(find.byIcon(Icons.warning_rounded), findsOneWidget);

    await tester.tap(find.text('Set server'));
    await tester.pumpAndSettle();
    expect(field(), findsOneWidget);
  });

  // Regression: while the saved address loads, the chip is neither "Set
  // server" nor a warning (cubic P3, server_chip.dart:46).
  testWidgets('the chip shows a loading state, not a missing server', (
    tester,
  ) async {
    final gate = Completer<void>();
    store = _GatedServerStore(gate);
    session = _Session(null);
    await tester.pumpWidget(
      relayTestApp(
        const _Host(releaseMode: false),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(store),
          sessionControllerProvider.overrideWith(() => session),
        ],
      ),
    );
    await tester.pump();

    final semantics = tester.ensureSemantics();
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.bySemanticsLabel('Getting things ready…'), findsOneWidget);
    semantics.dispose();
    expect(find.text('Set server'), findsNothing);
    expect(find.byIcon(Icons.warning_rounded), findsNothing);

    gate.complete();
    await tester.pumpAndSettle();
    expect(find.text('Server: 192.168.1.46:8080'), findsOneWidget);
  });

  // Unit check for ServerChip(enabled: false); sign_in_screen_test.dart drives
  // the real SignInScreen while login is in flight (agy6 #9).
  testWidgets('a disabled chip does not open the Server sheet', (tester) async {
    await pump(tester);
    await tester.pumpWidget(
      relayTestApp(
        const _Host(releaseMode: false, chipEnabled: false),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(store),
          sessionControllerProvider.overrideWith(() => session),
        ],
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Server: 192.168.1.46:8080'));
    await tester.pumpAndSettle();
    expect(field(), findsNothing);
  });

  // Regression (cubic P2, server_sheet.dart:59): a store read failure used
  // to escape the fire-and-forget prefill as an uncaught async error.
  testWidgets('a store read failure leaves the field empty, without throwing', (
    tester,
  ) async {
    store = _ThrowingServerStore();
    session = _Session(null);
    await tester.pumpWidget(
      relayTestApp(
        const _Host(releaseMode: false),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(store),
          sessionControllerProvider.overrideWith(() => session),
        ],
      ),
    );
    await tester.pumpAndSettle();

    await open(tester);

    expect(tester.takeException(), isNull);
    expect(field(), findsOneWidget);
    expect(tester.widget<TextField>(field()).controller?.text, isEmpty);
  });

  // Regression (cubic P1, agy6 #1): a storage write failure must surface as
  // the generic error instead of closing the sheet with "Server saved.".
  testWidgets('a store write failure keeps the sheet open with generic error', (
    tester,
  ) async {
    store = _ThrowingWriteServerStore()..serverUrl = 'http://192.168.1.46:8080';
    session = _Session(null);
    await tester.pumpWidget(
      relayTestApp(
        const _Host(releaseMode: false),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(store),
          sessionControllerProvider.overrideWith(() => session),
        ],
      ),
    );
    await tester.pumpAndSettle();

    await open(tester);
    await save(tester, 'https://relay.example.com');

    expect(
      find.text('Something went wrong on our side. Try again.'),
      findsOneWidget,
    );
    expect(find.text('Server saved.'), findsNothing);
    expect(field(), findsOneWidget);
    expect(store.serverUrl, 'http://192.168.1.46:8080');
  });

  // Regression (cubic P2, server_sheet.dart:104): dismissing the sheet
  // while the save was pending let the write finish behind it, leaving the
  // chip showing the cached old URL.
  testWidgets('the sheet cannot be dismissed while a save is pending', (
    tester,
  ) async {
    await pump(tester);
    final gate = session.holdNextSave();
    await open(tester);

    await tester.enterText(field(), 'https://relay.example.com');
    await tester.tap(find.text('Save'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));

    // System back is refused while busy...
    await tester.binding.handlePopRoute();
    await tester.pump();
    expect(field(), findsOneWidget);

    // ...and so is a barrier tap.
    await tester.tapAt(const Offset(10, 10));
    await tester.pump();
    expect(field(), findsOneWidget);

    gate.complete();
    await tester.pumpAndSettle();

    expect(field(), findsNothing);
    expect(session.saved, ['https://relay.example.com']);
  });

  testWidgets('the sheet fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    store = FakeSessionStore();
    await tester.pumpWidget(
      relayTestApp(
        const _Host(releaseMode: false),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(store),
        ],
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();
    await open(tester);

    expect(tester.takeException(), isNull);
    expect(field(), findsOneWidget);
  });
}
