import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart'
    show
        AppLifecycleState,
        BackButtonIcon,
        ListTile,
        Offset,
        Rect,
        Size,
        TextField;
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/features/auth/presentation/screens/restore_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/campfire/application/campfire_play_controller.dart';
import 'package:relay/features/campfire/application/campfire_providers.dart';
import 'package:relay/features/campfire/application/campfire_share.dart';
import 'package:relay/features/campfire/data/campfire_repository.dart';
import 'package:relay/features/campfire/data/guest_campfire_repository.dart';
import 'package:relay/features/campfire/domain/campfire_game.dart';
import 'package:relay/features/campfire/presentation/screens/campfire_screen.dart';
import 'package:relay/features/campfire/presentation/widgets/camp_square.dart';
import 'package:relay/features/campfire/presentation/widgets/campfire_play_view.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../core/ui/goldens/golden_harness.dart';
import '../../support/campfire_app.dart';
import '../../support/chat_fakes.dart';
import '../../support/fakes.dart';

class _Guest implements GuestCampfireRepository {
  _Guest(this.games);
  @override
  final FakeCampfireRepository games;
  bool failClear = false;
  bool failProgress = false;
  Completer<void>? clearGate;
  GuestProgress answer = const GuestProgress(
    solved: 0,
    started: 0,
    newForAccount: false,
  );
  void Function()? onSave;
  Completer<void>? saveGate;
  int saves = 0;
  bool recoveryNotice = false;
  Completer<void>? noticeGate;
  int noticeRequests = 0;
  int clears = 0;
  @override
  Future<void> clear() async {
    clears++;
    await clearGate?.future;
    if (failClear) throw const RelayFailure(RelayErrorCode.internal);
    games.games.clear();
  }

  @override
  Future<GuestProgress> progress() async {
    if (failProgress) throw const RelayFailure(RelayErrorCode.internal);
    return answer;
  }

  @override
  Future<void> saveToAccount({
    required String serverUrl,
    required String userId,
    required String sessionId,
  }) async {
    saves++;
    await saveGate?.future;
    onSave?.call();
  }

  @override
  Future<bool> takeRecoveryNotice() async {
    noticeRequests++;
    // It opens the store first, as every call does.
    if (games.failure case final failure?) throw failure;
    final notice = recoveryNotice;
    recoveryNotice = false;
    await noticeGate?.future;
    return notice;
  }
}

class _RestoreSession extends SessionController {
  @override
  SessionState build() =>
      const SessionState(status: SessionStatus.restoreFailed);
  @override
  Future<void> restore() async {}
}

const _info = 'Playing as a guest. Anyone who uses this phone can see it.';
const _link = '/campfire/$campfireDailyId';

FireCell square(WidgetTester tester, int cell) => tester
    .widget<CampSquare>(
      find.descendant(
        of: campfireSquare(cell),
        matching: find.byType(CampSquare),
      ),
    )
    .cell;

void main() {
  Future<void> choose(WidgetTester tester, String entry) async {
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text(entry));
    await tester.pumpAndSettle();
  }

  Future<void> clearGuest(WidgetTester tester) async {
    await choose(tester, 'Clear guest progress');
    await tester.tap(find.text('Clear guest progress').last);
  }

  Future<void> login(ProviderContainer container) => container
      .read(sessionControllerProvider.notifier)
      .login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'sam',
        password: 'password123',
      );

  Future<void> openLink(
    WidgetTester tester,
    ProviderContainer container,
  ) async {
    container.read(appRouterProvider).go(_link);
    await tester.pumpAndSettle();
    expect(find.text(_info), findsOneWidget);
  }

  Future<ProviderContainer> start(
    WidgetTester tester,
    _Guest? guest, {
    bool restore = false,
    FakeAuthRepository? auth,
    bool stored = false,
    FakeCampfireRepository? account,
    String server = 'http://127.0.0.1:8080',
  }) async {
    final start = tester.binding.clock.now();
    final container = ProviderContainer(
      overrides: [
        authRepositoryProvider.overrideWithValue(auth ?? FakeAuthRepository()),
        sessionStoreProvider.overrideWithValue(
          FakeSessionStore()
            ..serverUrl = server
            ..session = stored ? sampleSession() : null,
        ),
        chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
        myHandleProvider.overrideWith((ref) => Stream.value('sam')),
        guestCampfireProvider.overrideWithValue(guest),
        if (restore)
          sessionControllerProvider.overrideWith(_RestoreSession.new),
        if (guest != null) ...[
          campfireRepositoryProvider.overrideWith(
            (ref) =>
                ref.watch(sessionControllerProvider.select((s) => s.status)) ==
                    SessionStatus.signedIn
                ? account ?? knownCampfire()
                : guest.games,
          ),
          campfireChatPickerProvider.overrideWithValue(null),
          campfireClockProvider.overrideWithValue(() => campfireDay),
          campfireElapsedProvider.overrideWithValue(
            () => tester.binding.clock.now().difference(start),
          ),
        ],
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    await tester.pumpAndSettle();
    return container;
  }

  testWidgets('entry is absent when guest play is not installed', (
    tester,
  ) async {
    await start(tester, null);
    expect(find.text('Play without an account'), findsNothing);
  });

  for (final restore in [false, true]) {
    for (final enabled in [false, true]) {
      testWidgets('${restore ? 'restore' : 'sign in'} entry enabled=$enabled', (
        tester,
      ) async {
        final guest = enabled ? _Guest(knownCampfire()) : null;
        final container = await start(tester, guest, restore: restore);
        if (!restore) {
          container.read(appRouterProvider).go(AppRoutes.signIn);
          await tester.pumpAndSettle();
        }
        expect(
          find.text('Play without an account'),
          enabled ? findsOneWidget : findsNothing,
        );
        if (enabled) {
          await tester.ensureVisible(find.text('Play without an account'));
          await tester.tap(find.text('Play without an account'));
          await tester.pumpAndSettle();
          expect(
            find.text(
              'Playing as a guest. Anyone who uses this phone can see it.',
            ),
            findsOneWidget,
          );
          container.read(appRouterProvider).pop();
          await tester.pumpAndSettle();
          expect(find.text('Play without an account'), findsOneWidget);
        }
      });
    }
  }

  testWidgets('an unreadable guest store offers retry and confirmed clear', (
    tester,
  ) async {
    final guest = _Guest(knownCampfire())
      ..games.failure = const RelayFailure(RelayErrorCode.internal);
    await start(tester, guest);
    await tester.tap(find.text('Play without an account'));
    await tester.pumpAndSettle();
    expect(find.text('Retry'), findsOneWidget);
    await tester.ensureVisible(find.text('Clear guest progress'));
    await tester.tap(find.text('Clear guest progress'));
    await tester.pumpAndSettle();
    expect(find.text('Clear guest progress?'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(guest.clears, 0);
    guest.games.failure = null;
    await tester.ensureVisible(find.text('Retry'));
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(campfireSquare(1), findsOneWidget);
  });

  testWidgets('welcome scrolls at large text on a small phone', (tester) async {
    tester.view.physicalSize = const Size(320, 568);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await start(tester, _Guest(knownCampfire()));
    expect(find.text('Play without an account'), findsOneWidget);
    await tester.ensureVisible(find.text('Play without an account'));
    await tester.ensureVisible(find.text('Create account'));
    await tester.ensureVisible(find.text('I already have an account'));
    expect(tester.takeException(), isNull);
  });

  // The rule is the tap: no page guesses whether somebody saw the notice. It
  // stays for every guest page until "Got it", and never comes back after it.
  group('the recovery notice', () {
    final notice = find.text('Earlier guest progress could not be read.');
    final confirm = find.text('Got it');
    late _Guest guest;
    late ProviderContainer app;

    setUp(() {
      WidgetController.hitTestWarningShouldBeFatal = true;
      guest = _Guest(knownCampfire())..recoveryNotice = true;
    });
    tearDown(() => WidgetController.hitTestWarningShouldBeFatal = false);

    Future<void> play(WidgetTester tester) async {
      await tester.ensureVisible(find.text('Play without an account'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Play without an account'));
      await tester.pumpAndSettle();
    }

    Future<void> leave(WidgetTester tester) async {
      app.read(appRouterProvider).go(AppRoutes.welcome);
      await tester.pumpAndSettle();
      expect(find.text(_info), findsNothing);
    }

    /// It is on this page and, without a tap, on the next one. After the tap it
    /// is on neither.
    Future<void> expectUntilTheTap(WidgetTester tester) async {
      expect(notice, findsOneWidget);
      await leave(tester);
      await play(tester);
      expect(notice, findsOneWidget);
      await tester.ensureVisible(confirm);
      await tester.pumpAndSettle();
      await tester.tap(confirm);
      await tester.pumpAndSettle();
      expect(notice, findsNothing);
      await leave(tester);
      await play(tester);
      expect(notice, findsNothing);
    }

    testWidgets('stays until the tap', (tester) async {
      app = await start(tester, guest);
      await play(tester);
      await expectUntilTheTap(tester);
    });

    testWidgets('can come after its page was left', (tester) async {
      guest.noticeGate = Completer<void>();
      app = await start(tester, guest);
      await play(tester);
      expect(guest.noticeRequests, 1);
      await leave(tester);
      guest.noticeGate!.complete();
      await play(tester);
      await expectUntilTheTap(tester);
    });

    for (final cover in ['Sign in', 'How to play', 'Clear guest progress']) {
      testWidgets('can come under "$cover"', (tester) async {
        guest.noticeGate = Completer<void>();
        app = await start(tester, guest);
        await play(tester);
        if (cover == 'Sign in') {
          await tester.tap(find.text(cover));
          await tester.pumpAndSettle();
        } else {
          await choose(tester, cover);
        }
        guest.noticeGate!.complete();
        await tester.pumpAndSettle();
        if (cover == 'Sign in') {
          await login(app);
          await tester.pumpAndSettle();
          expect(notice, findsNothing);
          unawaited(app.read(sessionControllerProvider.notifier).logout());
          await tester.pumpAndSettle();
        } else {
          await leave(tester);
        }
        await play(tester);
        await expectUntilTheTap(tester);
      });
    }

    testWidgets('can come while the app is inactive', (tester) async {
      guest.noticeGate = Completer<void>();
      app = await start(tester, guest);
      await play(tester);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      guest.noticeGate!.complete();
      await tester.pumpAndSettle();
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pumpAndSettle();
      await expectUntilTheTap(tester);
    });

    testWidgets('stays when the puzzle is solved', (tester) async {
      guest = _Guest(knownCampfire(game: solvedCampfireGame()))
        ..recoveryNotice = true;
      app = await start(tester, guest);
      await play(tester);
      expect(find.text('Sign in to share'), findsOneWidget);
      await expectUntilTheTap(tester);
    });

    testWidgets('comes with a retry that opens the store', (tester) async {
      guest.games.failure = const RelayFailure(RelayErrorCode.internal);
      app = await start(tester, guest);
      await play(tester);
      expect(notice, findsNothing);
      guest.games.failure = null;
      await tester.ensureVisible(find.text('Retry'));
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(campfireSquare(1), findsOneWidget);
      await expectUntilTheTap(tester);
    });

    testWidgets('leaves a page below with the tap too', (tester) async {
      app = await start(tester, guest);
      await play(tester);
      app.read(appRouterProvider).push('/campfire/p-1-6').ignore();
      await tester.pumpAndSettle();
      await tester.tap(confirm);
      await tester.pumpAndSettle();
      app.read(appRouterProvider).pop();
      await tester.pumpAndSettle();
      expect(find.text(_info), findsOneWidget);
      expect(notice, findsNothing);
    });

    for (final late in [false, true]) {
      testWidgets('is dropped by a clear, late=$late', (tester) async {
        if (late) guest.noticeGate = Completer<void>();
        app = await start(tester, guest);
        await play(tester);
        expect(notice, late ? findsNothing : findsOneWidget);
        await clearGuest(tester);
        await tester.pumpAndSettle();
        guest.noticeGate?.complete();
        await tester.pumpAndSettle();
        expect(notice, findsNothing);
        await leave(tester);
        await play(tester);
        expect(notice, findsNothing);
      });
    }

    testWidgets('can be scrolled to and tapped on a low page with large text', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(320, 568)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      app = await start(tester, guest);
      await play(tester);
      await tester.dragUntilVisible(
        confirm.hitTestable(),
        find.byType(CampfirePlayView),
        const Offset(0, -60),
      );
      await tester.pumpAndSettle();
      await tester.tap(confirm);
      await tester.pumpAndSettle();
      expect(notice, findsNothing);
      expect(tester.takeException(), isNull);
      await leave(tester);
      await play(tester);
      expect(notice, findsNothing);
    });
  });

  testWidgets(
    'entry opens without a server, retains the board, and confirms clear',
    (tester) async {
      final guest = _Guest(knownCampfire());
      final container = await start(tester, guest);
      await tester.tap(find.text('Play without an account'));
      await tester.pumpAndSettle();
      expect(
        find.text('Playing as a guest. Anyone who uses this phone can see it.'),
        findsOneWidget,
      );
      await tester.tap(campfireSquare(1));
      await tester.pumpAndSettle();
      container.read(appRouterProvider).pop();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Play without an account'));
      await tester.pumpAndSettle();
      expect(guest.games.games[campfireDailyId]!.filled, 1);
      await tester.tap(find.byTooltip('More options'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Clear guest progress'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(guest.clears, 0);
      await tester.tap(find.byTooltip('More options'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Clear guest progress'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Clear guest progress').last);
      await tester.pumpAndSettle();
      expect(guest.clears, 1);
      expect(guest.games.games[campfireDailyId]?.filled ?? 0, 0);
      // The same page with an empty board, and its timer runs from zero.
      expect(find.byType(CampfireScreen, skipOffstage: false), findsOneWidget);
      expect(square(tester, 1), FireCell.empty);
      expect(find.text('0:00'), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      expect(find.text('0:05'), findsOneWidget);
    },
  );

  testWidgets('clear failure stays visible and can be retried', (tester) async {
    final guest = _Guest(knownCampfire())..failClear = true;
    await start(tester, guest);
    await tester.tap(find.text('Play without an account'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Clear guest progress'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Clear guest progress').last);
    await tester.pumpAndSettle();
    expect(guest.clears, 1);
    guest.failClear = false;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(guest.clears, 2);
  });

  testWidgets('a solved guest puzzle offers sign in to share', (tester) async {
    final guest = _Guest(knownCampfire(game: solvedCampfireGame()));
    await start(tester, guest);
    await tester.tap(find.text('Play without an account'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign in to share'));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets('saved progress is not undone by the open puzzle', (
    tester,
  ) async {
    final account = knownCampfire();
    final guest = _Guest(
      knownCampfire(),
    )..answer = const GuestProgress(solved: 1, started: 0, newForAccount: true);
    guest.onSave = () {
      guest.answer = const GuestProgress(
        solved: 1,
        started: 0,
        newForAccount: false,
      );
      account.games[campfireDailyId] = campfireGame(fires: [2]);
    };
    final container = await start(
      tester,
      guest,
      stored: true,
      account: account,
    );
    final router = container.read(appRouterProvider)..push(_link).ignore();
    await tester.pumpAndSettle();
    await tester.tap(campfireSquare(1));
    await tester.pumpAndSettle();
    await choose(tester, 'Save guest progress');
    await tester.tap(find.text('Save progress'));
    await tester.pumpAndSettle();
    expect(square(tester, 2), FireCell.fire);
    await tester.pump(const Duration(seconds: 3));
    router.pop();
    await tester.pumpAndSettle();
    final saved = account.games[campfireDailyId]!.cells;
    expect(saved[1], FireCell.empty);
    expect(saved[2], FireCell.fire);
  });

  group('moves of the account that wait for a save', () {
    late FakeCampfireRepository account;
    late _Guest guest;

    setUp(() {
      account = knownCampfire();
      guest = _Guest(knownCampfire())
        ..answer = const GuestProgress(
          solved: 0,
          started: 1,
          newForAccount: true,
        );
    });

    void expectBoth(WidgetTester tester) {
      for (final cells in [1, 3]) {
        expect(square(tester, cells), FireCell.mark);
        expect(account.games[campfireDailyId]!.cells[cells], FireCell.mark);
      }
    }

    /// The first save is on its way; the second move waits for it.
    Future<Completer<void>> twoMoves(WidgetTester tester) async {
      final gate = account.gate = Completer<void>();
      await tester.tap(campfireSquare(1));
      await tester.pump();
      await tester.tap(campfireSquare(3));
      await tester.pump();
      return gate;
    }

    Future<ProviderContainer> openSignedIn(WidgetTester tester) async {
      final app = await start(tester, guest, stored: true, account: account);
      app.read(appRouterProvider).push(_link).ignore();
      await tester.pumpAndSettle();
      return app;
    }

    Future<void> copy(WidgetTester tester) async {
      await choose(tester, 'Save guest progress');
      await tester.tap(find.text('Save progress'));
      await tester.pump();
    }

    testWidgets('survive a guest clear that ends after the sign-in', (
      tester,
    ) async {
      guest.clearGate = Completer<void>();
      final app = await start(tester, guest, account: account);
      await openLink(tester, app);
      await clearGuest(tester);
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(guest.clears, 1);
      app.read(appRouterProvider).go(AppRoutes.welcome);
      await tester.pumpAndSettle();
      await login(app);
      await tester.pumpAndSettle();
      app.read(appRouterProvider).push(_link).ignore();
      await tester.pumpAndSettle();
      final gate = await twoMoves(tester);
      guest.clearGate!.complete();
      await tester.pump();
      await tester.pump();
      account.gate = null;
      gate.complete();
      await tester.pumpAndSettle();
      expectBoth(tester);
    });

    for (final fails in [false, true]) {
      testWidgets('are done before a copy starts, the save fails=$fails', (
        tester,
      ) async {
        await openSignedIn(tester);
        final gate = await twoMoves(tester);
        await copy(tester);
        expect(guest.saves, 0);
        if (fails) {
          account.failure = const RelayFailure(RelayErrorCode.internal);
        }
        guest.onSave = () => account.failure = null;
        account.gate = null;
        gate.complete();
        await tester.pumpAndSettle();
        expect(guest.saves, 1);
        expect(find.text('Guest progress saved.'), findsOneWidget);
        if (!fails) expectBoth(tester);
      });
    }

    testWidgets('that came during the copy are done before the refresh', (
      tester,
    ) async {
      final app = await openSignedIn(tester);
      guest.saveGate = Completer<void>();
      await copy(tester);
      expect(guest.saves, 1);
      final gate = account.gate = Completer<void>();
      app.read(campfirePlayProvider(campfireDailyId).notifier)
        ..tap(1)
        ..tap(3);
      await tester.pump();
      guest.saveGate!.complete();
      await tester.pump();
      await tester.pump();
      account.gate = null;
      gate.complete();
      await tester.pumpAndSettle();
      expectBoth(tester);
    });

    testWidgets('hold a copy up only for a while', (tester) async {
      await openSignedIn(tester);
      final gate = await twoMoves(tester);
      await copy(tester);
      await tester.pump(const Duration(seconds: 4));
      expect(guest.saves, 0);
      await tester.pump(const Duration(seconds: 2));
      expect(guest.saves, 1);
      account.gate = null;
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.text('Guest progress saved.'), findsOneWidget);
    });
  });

  testWidgets('signing in from a puzzle link leaves Sign in', (tester) async {
    final container = await start(tester, _Guest(knownCampfire()));
    await openLink(tester, container);
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    await login(container);
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen, skipOffstage: false), findsNothing);
    expect(find.byType(ChatsScreen), findsOneWidget);
  });

  testWidgets('a restore from a puzzle link leaves Restore', (tester) async {
    final auth = FakeAuthRepository()
      ..failures['restore'] = const RelayFailure(RelayErrorCode.network);
    final container = await start(
      tester,
      _Guest(knownCampfire()),
      auth: auth,
      stored: true,
    );
    expect(find.byType(RestoreScreen), findsOneWidget);
    await openLink(tester, container);
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.byType(RestoreScreen), findsOneWidget);
    auth.failures.clear();
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(find.byType(RestoreScreen, skipOffstage: false), findsNothing);
    expect(find.byType(ChatsScreen), findsOneWidget);
  });

  testWidgets('cleared progress does not come back from a page below', (
    tester,
  ) async {
    const practice = 'p-1-6';
    final guest = _Guest(knownCampfire());
    final container = await start(tester, guest);
    final router = container.read(appRouterProvider)..go('/campfire/$practice');
    await tester.pumpAndSettle();
    await tester.tap(campfireSquare(1));
    await tester.pumpAndSettle();
    router.push('/campfire/p-2-6').ignore();
    await tester.pumpAndSettle();
    await tester.tap(campfireSquare(3));
    await tester.pumpAndSettle();
    expect(guest.games.games[practice]!.filled, 1);
    await clearGuest(tester);
    await tester.pumpAndSettle();
    expect(router.state.uri.path, _link);
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('0:02'), findsOneWidget);
    router.pop();
    await tester.pumpAndSettle();
    expect(square(tester, 1), FireCell.empty);
    await tester.pump(const Duration(seconds: 2));
    router.go(AppRoutes.welcome);
    await tester.pumpAndSettle();
    expect(guest.games.games[practice]?.filled ?? 0, 0);
    expect(guest.games.games.containsKey('p-2-6'), isFalse);
  });

  testWidgets('closing the page while it clears keeps nothing either', (
    tester,
  ) async {
    const practice = 'p-1-6';
    final guest = _Guest(knownCampfire())..clearGate = Completer<void>();
    final container = await start(tester, guest);
    final router = container.read(appRouterProvider)..go('/campfire/$practice');
    await tester.pumpAndSettle();
    await tester.tap(campfireSquare(1));
    await tester.pumpAndSettle();
    router.push(_link).ignore();
    await tester.pumpAndSettle();
    await clearGuest(tester);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(guest.clears, 1);
    router.pop();
    await tester.pumpAndSettle();
    guest.clearGate!.complete();
    await tester.pumpAndSettle();
    expect(square(tester, 1), FireCell.empty);
    router.go(AppRoutes.welcome);
    await tester.pumpAndSettle();
    expect(guest.games.games[practice]?.filled ?? 0, 0);
  });

  for (final scale in [1.0, 1.15, 1.3, 1.5, 2.0]) {
    testWidgets('the puzzle has room at text scale $scale on 320x568', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(320, 568);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final guest = _Guest(knownCampfire());
      final container = await start(tester, guest);
      await openLink(tester, container);
      expect(
        tester.getSize(find.byType(CampfirePlayView)).height,
        greaterThanOrEqualTo(200),
      );
      await tester.ensureVisible(campfireSquare(1));
      await tester.pumpAndSettle();
      await tester.tap(campfireSquare(1));
      await tester.pumpAndSettle();
      expect(guest.games.games[campfireDailyId]!.filled, 1);
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('a failed count is asked again when Campfire opens', (
    tester,
  ) async {
    final guest = _Guest(knownCampfire())
      ..failProgress = true
      ..answer = const GuestProgress(
        solved: 1,
        started: 0,
        newForAccount: true,
      );
    final container = await start(tester, guest);
    await login(container);
    await tester.pumpAndSettle();
    expect(find.byType(ChatsScreen), findsOneWidget);
    guest.failProgress = false;
    container.read(appRouterProvider).push(_link).ignore();
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    expect(find.text('Save guest progress'), findsOneWidget);
  });

  for (final restore in [false, true]) {
    testWidgets('Android Back leaves a puzzle link for '
        '${restore ? 'Restore' : 'Welcome'}', (tester) async {
      final container = await start(
        tester,
        _Guest(knownCampfire()),
        restore: restore,
      );
      await openLink(tester, container);
      expect(find.byType(BackButtonIcon), findsNothing);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(
        find.byType(restore ? RestoreScreen : WelcomeScreen),
        findsOneWidget,
      );
      expect(find.byType(CampfireScreen), findsNothing);
    });
  }

  testWidgets('the entry waits while a sign-in runs', (tester) async {
    final auth = FakeAuthRepository()..loginGate = Completer<void>();
    final container = await start(tester, _Guest(knownCampfire()), auth: auth);
    final signedIn = login(container);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    final card = find.ancestor(
      of: find.text('Play without an account'),
      matching: find.byType(ListTile),
    );
    expect(tester.widget<ListTile>(card).enabled, isFalse);
    await tester.tap(find.text('Play without an account'));
    container.read(appRouterProvider).go(AppRoutes.signIn);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await tester.ensureVisible(find.text('Play without an account'));
    await tester.tap(find.text('Play without an account'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(CampfireScreen), findsNothing);
    auth.loginGate!.complete();
    await signedIn;
    await tester.pumpAndSettle();
  });

  testWidgets('the entry waits while a restore runs', (tester) async {
    final auth = FakeAuthRepository()
      ..failures['restore'] = const RelayFailure(RelayErrorCode.network);
    await start(tester, _Guest(knownCampfire()), auth: auth, stored: true);
    auth.restoreGate = Completer<void>();
    await tester.tap(find.text('Try again'));
    await tester.pump();
    await tester.tap(find.text('Play without an account'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(CampfireScreen), findsNothing);
    auth.restoreGate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('a double tap on Sign in opens one page', (tester) async {
    final container = await start(tester, _Guest(knownCampfire()));
    await openLink(tester, container);
    final signIn = tester.getCenter(find.text('Sign in'));
    await tester.tapAt(signIn);
    await tester.tapAt(signIn);
    await tester.pumpAndSettle();
    expect(
      container
          .read(appRouterProvider)
          .routerDelegate
          .currentConfiguration
          .matches
          .whereType<ImperativeRouteMatch>(),
      hasLength(1),
    );
  });

  testWidgets('the menu is named for what it holds', (tester) async {
    final container = await start(tester, _Guest(knownCampfire()));
    await openLink(tester, container);
    expect(find.byTooltip('More options'), findsOneWidget);
    expect(find.byTooltip('How to play'), findsNothing);
  });

  group('with no server saved, as after a first install of a release', () {
    final address = find.widgetWithText(TextField, 'Server address');

    setUp(() => debugDefaultServerUrlOverride = '');
    tearDown(() => debugDefaultServerUrlOverride = null);

    for (final (button, solved) in [
      ('Sign in', false),
      ('Sign in to share', true),
    ]) {
      testWidgets('"$button" asks for one first', (tester) async {
        final guest = _Guest(
          knownCampfire(game: solved ? solvedCampfireGame() : null),
        );
        final container = await start(tester, guest, server: '');
        await openLink(tester, container);
        if (!solved) {
          await tester.tap(campfireSquare(1));
          await tester.pumpAndSettle();
        }
        final before = guest.games.games[campfireDailyId]!.cells;

        await tester.tap(find.text(button));
        await tester.pumpAndSettle();
        expect(address, findsOneWidget);
        await tester.tapAt(const Offset(10, 10));
        await tester.pumpAndSettle();
        expect(address, findsNothing);
        expect(find.byType(SignInScreen), findsNothing);
        expect(find.byType(CampfireScreen), findsOneWidget);
        expect(guest.games.games[campfireDailyId]!.cells, before);

        await tester.tap(find.text(button));
        await tester.pumpAndSettle();
        await tester.enterText(address, 'https://relay.example.com');
        await tester.tap(find.text('Save'));
        await tester.pumpAndSettle();
        expect(find.byType(SignInScreen), findsOneWidget);
      });
    }

    testWidgets('Restore is not asked: its session has a server', (
      tester,
    ) async {
      final container = await start(
        tester,
        _Guest(knownCampfire()),
        restore: true,
        server: '',
      );
      await openLink(tester, container);
      await tester.tap(find.text('Sign in'));
      await tester.pumpAndSettle();
      expect(address, findsNothing);
      expect(find.byType(RestoreScreen), findsOneWidget);
    });
  });

  group('a puzzle link that starts the app', () {
    Future<void> launch(
      WidgetTester tester, {
      String link = _link,
      bool restore = false,
      bool stored = false,
    }) async {
      tester.platformDispatcher.defaultRouteNameTestValue = link;
      addTearDown(tester.platformDispatcher.clearDefaultRouteNameTestValue);
      await start(
        tester,
        _Guest(knownCampfire()),
        restore: restore,
        stored: stored,
        auth: FakeAuthRepository()..restoreResult = sampleSession(),
      );
    }

    testWidgets('opens the puzzle for a guest, and Back is Welcome', (
      tester,
    ) async {
      await launch(tester);
      expect(find.text(_info), findsOneWidget);
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(find.byType(WelcomeScreen), findsOneWidget);
    });

    testWidgets('opens it when the session cannot be restored', (tester) async {
      await launch(tester, restore: true);
      expect(find.text(_info), findsOneWidget);
    });

    testWidgets('is no way around a session', (tester) async {
      await launch(tester, stored: true);
      expect(find.text(_info), findsNothing);
      expect(find.byType(ChatsScreen), findsOneWidget);
    });

    testWidgets('that is no puzzle ends on Welcome', (tester) async {
      await launch(tester, link: '/campfire/nonsense');
      expect(find.byType(WelcomeScreen), findsOneWidget);
    });
  });

  group('room for the board at normal text size', () {
    setUpAll(loadGoldenFonts);

    Future<(Rect view, Rect board)> measure(
      WidgetTester tester,
      Size size,
      int squares, {
      double inset = 0,
    }) async {
      tester.view
        ..physicalSize = size
        ..devicePixelRatio = 1
        ..padding = FakeViewPadding(top: inset)
        ..viewPadding = FakeViewPadding(top: inset);
      addTearDown(tester.view.reset);
      final guest = _Guest(knownCampfire(game: campfireGame(size: squares)));
      final container = await start(tester, guest);
      await openLink(tester, container);
      expect(tester.takeException(), isNull);
      return (
        tester.getRect(find.byType(CampfirePlayView)),
        tester
            .getRect(campfireSquare(0))
            .expandToInclude(
              tester.getRect(campfireSquare(squares * squares - 1)),
            ),
      );
    }

    for (final squares in [6, 7, 8]) {
      testWidgets('all of $squares rows are in sight at 360x640', (
        tester,
      ) async {
        final (view, board) = await measure(
          tester,
          const Size(360, 640),
          squares,
        );
        expect(board.top, greaterThanOrEqualTo(view.top));
        expect(board.bottom, lessThanOrEqualTo(view.bottom));
        // ADR-079: not smaller than an account's.
        expect(board.width / squares, greaterThanOrEqualTo(44));
      });
    }

    for (final (size, squares, side) in const [
      (Size(320, 568), 7, 312 / 7),
      (Size(320, 568), 8, 39.0),
      (Size(640, 360), 7, 48.0),
      (Size(568, 320), 7, 48.0),
    ]) {
      testWidgets('$squares rows at $size: the guest row scrolls away', (
        tester,
      ) async {
        final (view, board) = await measure(tester, size, squares);
        expect(board.width / squares, greaterThanOrEqualTo(side - 0.01));
        // Nothing stands between the title and the page.
        expect(view.top, 56);
        final row = find.text(_info);
        await tester.ensureVisible(campfireSquare(squares * squares - 1));
        await tester.pumpAndSettle();
        expect(tester.getRect(row).top, lessThan(view.top));
        if (board.height <= view.height) {
          final first = tester.getRect(campfireSquare(0));
          expect(first.top, greaterThanOrEqualTo(view.top));
        }
      });
    }

    testWidgets('a status bar makes the page low too', (tester) async {
      final (_, board) = await measure(
        tester,
        const Size(360, 700),
        8,
        inset: 32,
      );
      expect(board.width / 8, greaterThanOrEqualTo(44));
    });
  });
}
