import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/together/guest_progress_sheet.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/campfire/data/guest_campfire_repository.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/campfire_fakes.dart';

const _identity = SessionIdentity(
  userId: 'one',
  deviceId: 'device',
  sessionId: 'session',
  serverUrl: 'https://example.test',
);
const _progress = GuestProgress(solved: 2, started: 1, newForAccount: true);

class _Session extends SessionController {
  @override
  SessionState build() =>
      const SessionState(status: SessionStatus.signedIn, identity: _identity);
  void signOut() => state = const SessionState(status: SessionStatus.signedOut);
  void newSession() => state = const SessionState(
    status: SessionStatus.signedIn,
    identity: SessionIdentity(
      userId: 'one',
      deviceId: 'device',
      sessionId: 'new-session',
      serverUrl: 'https://example.test',
    ),
  );
}

class _InteractiveSession extends _Session {
  @override
  SessionState build() => const SessionState(
    status: SessionStatus.signedIn,
    identity: _identity,
    interactive: true,
  );
}

class _Guest implements GuestCampfireRepository {
  @override
  final games = FakeCampfireRepository();
  int calls = 0;
  bool fail = false;
  Completer<void>? gate;
  @override
  Future<void> saveToAccount({
    required String serverUrl,
    required String userId,
    required String sessionId,
  }) async {
    calls++;
    await gate?.future;
    if (fail) throw const RelayFailure(RelayErrorCode.internal);
  }

  int asked = 0;
  bool failProgress = false;
  Completer<void>? progressGate;
  @override
  Future<void> clear() async {}
  @override
  Future<GuestProgress> progress() async {
    asked++;
    await progressGate?.future;
    if (failProgress) throw const RelayFailure(RelayErrorCode.internal);
    return _progress;
  }

  @override
  Future<bool> takeRecoveryNotice() async => false;
}

void main() {
  Future<ProviderContainer> open(WidgetTester tester, _Guest guest) async {
    final container = ProviderContainer(
      overrides: [
        sessionControllerProvider.overrideWith(_Session.new),
        guestCampfireProvider.overrideWithValue(guest),
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: Scaffold(
            body: Builder(
              builder: (context) => TextButton(
                onPressed: () => showGuestProgressSheet(
                  context,
                  _identity,
                  'sam',
                  _progress,
                ),
                child: const Text('Open'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    return container;
  }

  for (final interactive in [true, false]) {
    testWidgets('automatic prompt interactive=$interactive', (tester) async {
      final guest = _Guest();
      final container = ProviderContainer(
        overrides: [
          sessionControllerProvider.overrideWith(
            interactive ? _InteractiveSession.new : _Session.new,
          ),
          guestCampfireProvider.overrideWithValue(guest),
          myHandleProvider.overrideWith((ref) => Stream.value('sam')),
        ],
      );
      addTearDown(container.dispose);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            theme: AppTheme.forLook(RelayLook.fresh),
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: const Scaffold(
              body: GuestProgressPrompt(child: Text('Chats')),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text('Save progress'),
        interactive ? findsOneWidget : findsNothing,
      );
      expect(guest.calls, 0);
    });
  }

  testWidgets('not now closes without saving', (tester) async {
    final guest = _Guest();
    await open(tester, guest);
    await tester.tap(find.text('Not now'));
    await tester.pumpAndSettle();
    expect(guest.calls, 0);
    expect(find.text('Save progress'), findsNothing);
  });

  testWidgets('failure stays open and saving again retries', (tester) async {
    final guest = _Guest()..fail = true;
    await open(tester, guest);
    await tester.tap(find.text('Save progress'));
    await tester.pumpAndSettle();
    expect(find.text('Save progress'), findsOneWidget);
    guest.fail = false;
    await tester.tap(find.text('Save progress'));
    await tester.pumpAndSettle();
    expect(guest.calls, 2);
    expect(find.text('Save progress'), findsNothing);
  });

  testWidgets('double tap starts one save and sign out closes the sheet', (
    tester,
  ) async {
    final guest = _Guest()..gate = Completer<void>();
    final container = await open(tester, guest);
    await tester.tap(find.text('Save progress'));
    await tester.pump();
    await tester.tap(find.byType(RelayButton).first, warnIfMissed: false);
    expect(guest.calls, 1);
    (container.read(sessionControllerProvider.notifier) as _Session).signOut();
    await tester.pumpAndSettle();
    expect(find.text('Save progress'), findsNothing);
    guest.gate!.complete();
    await tester.pump();
  });

  testWidgets('a new session for the same account closes the sheet', (
    tester,
  ) async {
    final guest = _Guest()..gate = Completer<void>();
    final container = await open(tester, guest);
    await tester.tap(find.text('Save progress'));
    await tester.pump();
    (container.read(sessionControllerProvider.notifier) as _Session)
        .newSession();
    await tester.pumpAndSettle();
    expect(find.text('Save progress'), findsNothing);
    guest.gate!.complete();
    await tester.pump();
    expect(guest.calls, 1);
    expect(find.text('Guest progress saved.'), findsNothing);
  });

  for (final way in ['barrier', 'back', 'drag']) {
    testWidgets('the sheet stays while it saves: $way', (tester) async {
      final guest = _Guest()..gate = Completer<void>();
      await open(tester, guest);
      await tester.tap(find.text('Save progress'));
      await tester.pump();
      switch (way) {
        case 'barrier':
          await tester.tapAt(const Offset(10, 10));
        case 'back':
          await tester.binding.handlePopRoute();
        case 'drag':
          await tester.fling(
            find.text('Save guest progress to @sam?'),
            const Offset(0, 400),
            2000,
          );
      }
      // The button turns as long as it saves.
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(BottomSheet), findsOneWidget);
      guest.gate!.complete();
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsNothing);
      expect(find.text('Guest progress saved.'), findsOneWidget);
    });
  }

  testWidgets('a save that ends after its sheet still refreshes', (
    tester,
  ) async {
    final guest = _Guest()..gate = Completer<void>();
    final container = await open(tester, guest);
    container.listen(guestProgressProvider, (_, _) {});
    await tester.tap(find.text('Save progress'));
    await tester.pump();
    (container.read(sessionControllerProvider.notifier) as _Session)
        .newSession();
    await tester.pumpAndSettle();
    final asked = guest.asked;
    guest.gate!.complete();
    await tester.pumpAndSettle();
    expect(guest.asked, asked + 1);
  });

  testWidgets('a sheet that is gone is not removed again', (tester) async {
    final container = await open(tester, _Guest());
    // Both come before the next frame, which takes the sheet away.
    (container.read(sessionControllerProvider.notifier) as _Session)
      ..signOut()
      ..newSession();
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.byType(BottomSheet), findsNothing);
  });

  /// Chats in the app's navigator, or in the one of the Memes shell.
  Future<NavigatorState> openChats(
    WidgetTester tester,
    _Guest guest, {
    bool shell = false,
  }) async {
    final root = GlobalKey<NavigatorState>();
    const chats = Scaffold(body: GuestProgressPrompt(child: Text('Chats')));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          sessionControllerProvider.overrideWith(_InteractiveSession.new),
          guestCampfireProvider.overrideWithValue(guest),
          myHandleProvider.overrideWith((ref) => Stream.value('sam')),
        ],
        child: MaterialApp(
          navigatorKey: root,
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: shell
              ? Navigator(
                  onGenerateRoute: (_) =>
                      MaterialPageRoute<void>(builder: (_) => chats),
                )
              : chats,
        ),
      ),
    );
    await tester.pump();
    return root.currentState!;
  }

  for (final shell in [false, true]) {
    for (final cover in ['dialog', 'page']) {
      testWidgets('the question waits under a $cover, shell=$shell', (
        tester,
      ) async {
        final guest = _Guest()..progressGate = Completer<void>();
        final root = await openChats(tester, guest, shell: shell);
        if (cover == 'dialog') {
          showDialog<void>(
            context: root.context,
            builder: (_) => const AlertDialog(title: Text('Cover')),
          ).ignore();
        } else {
          root
              .push(
                MaterialPageRoute<void>(
                  builder: (_) => const Scaffold(body: Text('Cover')),
                ),
              )
              .ignore();
        }
        await tester.pump();
        guest.progressGate!.complete();
        await tester.pumpAndSettle();
        expect(find.text('Cover'), findsOneWidget);
        expect(find.text('Save progress', skipOffstage: false), findsNothing);
        root.pop();
        await tester.pumpAndSettle();
        expect(find.text('Save progress'), findsOneWidget);
        await tester.tap(find.text('Not now'));
        await tester.pumpAndSettle();
        // Once for each sign-in.
        root
            .push(
              MaterialPageRoute<void>(
                builder: (_) => const Scaffold(body: Text('Cover')),
              ),
            )
            .ignore();
        await tester.pumpAndSettle();
        root.pop();
        await tester.pumpAndSettle();
        expect(find.text('Save progress'), findsNothing);
      });
    }

    testWidgets('a failed count is asked again when Chats is back, '
        'shell=$shell', (tester) async {
      final guest = _Guest()..failProgress = true;
      final root = await openChats(tester, guest, shell: shell);
      await tester.pumpAndSettle();
      expect(guest.asked, 1);
      expect(find.text('Save progress'), findsNothing);
      guest.failProgress = false;
      root
          .push(
            MaterialPageRoute<void>(
              builder: (_) => const Scaffold(body: Text('Cover')),
            ),
          )
          .ignore();
      await tester.pumpAndSettle();
      root.pop();
      await tester.pumpAndSettle();
      expect(guest.asked, 2);
      expect(find.text('Save progress'), findsOneWidget);
    });
  }
}
