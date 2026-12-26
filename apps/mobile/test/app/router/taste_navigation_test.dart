import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/memes_not_available_screen.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/core/ui/brand/relay_meme_icon.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_fab.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/core/ui/tokens/relay_spacing.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/chat_fakes.dart';
import '../../support/contact_fakes.dart';
import '../../support/fakes.dart';

class _App {
  _App({
    bool? taste,
    bool signedIn = true,
    FakeChatRepository? chats,
    FakeAuthRepository? auth,
    FakeSessionStore? store,
  }) : auth = auth ?? FakeAuthRepository(),
       store =
           store ??
           (FakeSessionStore()
             ..serverUrl = 'http://127.0.0.1:8080'
             ..session = signedIn ? sampleSession() : null),
       chats = chats ?? FakeChatRepository() {
    container = ProviderContainer(
      overrides: [
        if (taste != null) tasteSwitchProvider.overrideWithValue(taste),
        authRepositoryProvider.overrideWithValue(this.auth),
        sessionStoreProvider.overrideWithValue(this.store),
        chatRepositoryProvider.overrideWithValue(this.chats),
        contactsRepositoryProvider.overrideWithValue(FakeContactsRepository()),
        devicesRepositoryProvider.overrideWithValue(FakeDevicesRepository()),
        profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
        settingsRepositoryProvider.overrideWithValue(FakeSettingsRepository()),
      ],
    );
  }

  final FakeAuthRepository auth;
  final FakeSessionStore store;
  final FakeChatRepository chats;
  late final ProviderContainer container;

  GoRouter get router => container.read(appRouterProvider);
  String get location => router.state.uri.toString();

  Future<void> pump(WidgetTester tester, {bool settle = true}) async {
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(container: container, child: const RelayApp()),
    );
    if (settle) {
      await tester.pumpAndSettle();
    } else {
      await tester.pump();
    }
  }

  Future<void> go(WidgetTester tester, String location) async {
    router.go(location);
    await tester.pumpAndSettle();
  }
}

Future<void> _tap(WidgetTester tester, String text) async {
  final finder = find.text(text).last;
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  group('build switch off (default)', () {
    test('Memes needs the build switch and Android', () {
      expect(tasteEnabled(true, TargetPlatform.android), isTrue);
      expect(tasteEnabled(false, TargetPlatform.android), isFalse);
      expect(tasteEnabled(true, TargetPlatform.iOS), isFalse);
    });

    test('tasteSwitchProvider defaults to false', () {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      expect(container.read(tasteSwitchProvider), isFalse);
    });

    testWidgets(
      'has no /memes route, bar, or Memes text on first screens or Settings',
      (tester) async {
        final app = _App();
        await app.pump(tester);

        expect(find.byType(ChatsScreen), findsOneWidget);
        expect(find.byType(RelayNavBar), findsNothing);
        expect(find.byType(RelayAvatarButton), findsOneWidget);
        expect(find.textContaining('Memes'), findsNothing);
        expect(
          () => app.router.namedLocation(AppRoutes.tasteName),
          throwsA(anything),
        );

        await app.go(tester, AppRoutes.you);
        expect(find.byType(YouScreen), findsOneWidget);
        expect(find.byType(RelayNavBar), findsNothing);
        expect(find.textContaining('Memes'), findsNothing);
        for (final title in ['Devices', 'Settings', 'Sign out']) {
          expect(
            tester
                .widget<RelaySettingsRow>(
                  find.widgetWithText(RelaySettingsRow, title),
                )
                .tone,
            isNull,
          );
        }

        await app.go(tester, AppRoutes.settings);
        expect(find.byType(SettingsScreen), findsOneWidget);
        expect(find.byType(RelayNavBar), findsNothing);
        expect(find.textContaining('Memes'), findsNothing);

        for (final path in [
          AppRoutes.taste,
          '${AppRoutes.taste}/deck',
          '${AppRoutes.taste}/join',
          '${AppRoutes.taste}/match/c-1',
        ]) {
          await app.go(tester, path);
          expect(app.location, AppRoutes.chats, reason: path);
        }
      },
    );

    testWidgets('signed-out redirects /memes to Welcome', (tester) async {
      final app = _App(signedIn: false);
      await app.pump(tester);
      await app.go(tester, AppRoutes.taste);
      expect(app.location, AppRoutes.welcome);
      expect(find.byType(RelayNavBar), findsNothing);
    });

    testWidgets('preserves original chat list padding and FAB position', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1;
      tester.view.padding = const FakeViewPadding(bottom: 24);
      tester.view.viewPadding = const FakeViewPadding(bottom: 24);
      addTearDown(tester.view.reset);

      final off = _App(
        chats: FakeChatRepository()
          ..conversations = [
            for (var i = 0; i < 12; i++)
              conversation(id: 'c-$i', peerHandle: 'peer$i'),
          ],
      );
      await off.pump(tester);
      final list = tester.widget<ListView>(find.byType(ListView).first);
      expect(
        list.padding,
        const EdgeInsets.symmetric(vertical: RelaySpacing.xs),
      );
      final fabOff = tester.getRect(find.byType(RelayFab));
      expect(fabOff.bottom, 844 - 24 - 16);

      await tester.pumpWidget(const SizedBox.shrink());
      final on = _App(
        taste: true,
        chats: FakeChatRepository()..conversations = [conversation()],
      );
      await on.pump(tester);
      expect(
        tester.getRect(find.byType(RelayFab)).bottom,
        lessThan(fabOff.bottom),
      );
    });
  });

  group('build switch on', () {
    testWidgets('signed-out has no bar and redirects /memes to Welcome', (
      tester,
    ) async {
      final app = _App(taste: true, signedIn: false);
      await app.pump(tester);
      expect(find.byType(WelcomeScreen), findsOneWidget);
      expect(find.byType(RelayNavBar), findsNothing);
      await app.go(tester, AppRoutes.taste);
      expect(app.location, AppRoutes.welcome);
      expect(find.byType(RelayNavBar), findsNothing);
    });

    testWidgets(
      'shows three-place bar, hides avatar on Chats, tones You rows',
      (tester) async {
        final app = _App(taste: true);
        await app.pump(tester);

        expect(find.byType(RelayNavBar), findsOneWidget);
        expect(find.byType(RelayAvatarButton), findsNothing);
        expect(find.byType(RelayMemeIcon), findsOneWidget);

        await _tap(tester, 'Memes');
        expect(app.location, AppRoutes.taste);
        expect(find.byType(MemesNotAvailableScreen), findsOneWidget);
        expect(
          find.text('Memes is not open right now. Your chats work as always.'),
          findsOneWidget,
        );

        await _tap(tester, 'You');
        expect(app.location, AppRoutes.you);
        expect(find.byType(YouScreen), findsOneWidget);
        expect(
          tester
              .widget<RelaySettingsRow>(
                find.widgetWithText(RelaySettingsRow, 'Devices'),
              )
              .tone,
          RelaySettingsTone.accent,
        );
        expect(
          tester
              .widget<RelaySettingsRow>(
                find.widgetWithText(RelaySettingsRow, 'Settings'),
              )
              .tone,
          RelaySettingsTone.brand,
        );
        final signOutRow = tester.widget<RelaySettingsRow>(
          find.widgetWithText(RelaySettingsRow, 'Sign out'),
        );
        expect(signOutRow.destructive, isTrue);
        expect(signOutRow.tone, RelaySettingsTone.brand);

        await _tap(tester, 'Chats');
        expect(app.location, AppRoutes.chats);
      },
    );

    testWidgets('every deeper /memes/... address leads to /memes', (
      tester,
    ) async {
      final app = _App(taste: true);
      await app.pump(tester);

      for (final path in [
        '${AppRoutes.taste}/join',
        '${AppRoutes.taste}/deck',
        '${AppRoutes.taste}/summary',
        '${AppRoutes.taste}/introduction',
        '${AppRoutes.taste}/match/c-1',
        '${AppRoutes.taste}/settings',
        '${AppRoutes.taste}/a/b/c',
      ]) {
        await app.go(tester, path);
        expect(app.location, AppRoutes.taste, reason: path);
        expect(
          find.byType(MemesNotAvailableScreen),
          findsOneWidget,
          reason: path,
        );
        expect(find.byType(RelayNavBar), findsOneWidget, reason: path);
      }
    });

    testWidgets('deeper /memes/... deep link survives session restore', (
      tester,
    ) async {
      final gate = Completer<void>();
      final auth = FakeAuthRepository()..restoreGate = gate;
      final app = _App(taste: true, auth: auth);
      await app.pump(tester, settle: false);

      app.router.go('${AppRoutes.taste}/deck');
      await tester.pump();
      expect(app.location, AppRoutes.boot);

      gate.complete();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.taste);
      expect(find.byType(MemesNotAvailableScreen), findsOneWidget);
      expect(find.byType(RelayNavBar), findsOneWidget);
    });

    testWidgets('preserves scroll state per branch across tab switches', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(360, 640);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);

      final app = _App(
        taste: true,
        chats: FakeChatRepository()
          ..conversations = [
            for (var i = 0; i < 20; i++)
              conversation(id: 'c-$i', peerHandle: 'peer$i'),
          ],
      );
      await app.pump(tester);

      final list = find.byType(Scrollable).first;
      await tester.drag(list, const Offset(0, -300));
      await tester.pumpAndSettle();
      final offset = tester.state<ScrollableState>(list).position.pixels;
      expect(offset, greaterThan(0));

      await _tap(tester, 'Memes');
      expect(app.location, AppRoutes.taste);
      await _tap(tester, 'Chats');
      expect(app.location, AppRoutes.chats);
      expect(tester.state<ScrollableState>(list).position.pixels, offset);
    });

    testWidgets('hides bar on deeper screens and Back returns to Chats', (
      tester,
    ) async {
      final app = _App(taste: true);
      await app.pump(tester);

      for (final path in [
        AppRoutes.newChat,
        '/conversations/c-1',
        '/conversations/c-1/info',
        AppRoutes.devices,
        AppRoutes.settings,
        AppRoutes.blockedPeople,
        AppRoutes.licenses,
      ]) {
        await app.go(tester, path);
        expect(find.byType(RelayNavBar), findsNothing, reason: path);
      }

      await app.go(tester, AppRoutes.you);
      expect(find.byType(RelayNavBar), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);

      await _tap(tester, 'Memes');
      expect(app.location, AppRoutes.taste);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.chats);
    });

    testWidgets('keyboard hides the bar and restores it', (tester) async {
      final app = _App(taste: true);
      await app.pump(tester);
      expect(find.byType(RelayNavBar), findsOneWidget);

      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      addTearDown(tester.view.reset);
      await tester.pumpAndSettle();
      expect(find.byType(RelayNavBar), findsNothing);

      tester.view.viewInsets = FakeViewPadding.zero;
      await tester.pumpAndSettle();
      expect(find.byType(RelayNavBar), findsOneWidget);
    });

    testWidgets('signing out removes the bar', (tester) async {
      final app = _App(taste: true);
      await app.pump(tester);
      await _tap(tester, 'You');
      await _tap(tester, 'Sign out');
      await tester.tap(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.widgetWithText(RelayButton, 'Sign out'),
        ),
      );
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.welcome);
      expect(find.byType(RelayNavBar), findsNothing);
    });

    testWidgets('chat badge sums unread messages and announces count', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final chats = FakeChatRepository()
        ..conversations = [
          conversation(id: 'a', unread: 40),
          conversation(id: 'b', unread: 60),
        ];
      await _App(taste: true, chats: chats).pump(tester);
      expect(find.text('99+'), findsOneWidget);
      expect(
        find.bySemanticsLabel('Chats, 100 unread messages, tab 1 of 3'),
        findsOneWidget,
      );
      semantics.dispose();
    });

    testWidgets('changing account clears the old unread count', (tester) async {
      final chats = FakeChatRepository()
        ..conversations = [conversation(unread: 5)];
      final app = _App(taste: true, chats: chats);
      await app.pump(tester);
      expect(
        tester.widget<RelayNavBar>(find.byType(RelayNavBar)).items.first.count,
        5,
      );

      await app.container.read(sessionControllerProvider.notifier).logout();
      chats.conversations = [conversation(unread: 0)];
      app.auth.loginResult = const StoredSession(
        userId: 'user-2',
        deviceId: 'device-2',
        sessionId: 'session-2',
        refreshToken: 'new-refresh',
        serverUrl: 'http://127.0.0.1:8080',
      );
      await app.container
          .read(sessionControllerProvider.notifier)
          .login(
            serverUrl: 'http://127.0.0.1:8080',
            handle: 'other',
            password: 'password',
          );
      await tester.pumpAndSettle();
      expect(
        tester.widget<RelayNavBar>(find.byType(RelayNavBar)).items.first.count,
        0,
      );
    });

    testWidgets('snackbar stays above navigation', (tester) async {
      final app = _App(taste: true);
      await app.pump(tester);
      ScaffoldMessenger.of(tester.element(find.byType(RelayNavBar)))
          .showSnackBar(const SnackBar(content: Text('Notice')));
      await tester.pumpAndSettle();
      expect(
        tester.getRect(find.byType(SnackBar)).bottom,
        lessThanOrEqualTo(tester.getRect(find.byType(RelayNavBar)).top),
      );
    });

    for (final size in [
      const Size(320, 568),
      const Size(360, 640),
      const Size(390, 844),
      const Size(900, 1000),
    ]) {
      for (final scale in [1.0, 1.3, 2.0]) {
        testWidgets(
          'screens clear navigation without overflow at $size, $scale',
          (tester) async {
            tester.view.physicalSize = size;
            tester.view.devicePixelRatio = 1;
            tester.platformDispatcher.textScaleFactorTestValue = scale;
            addTearDown(tester.view.reset);
            addTearDown(tester.platformDispatcher.clearAllTestValues);

            final chats = FakeChatRepository()
              ..conversations = [
                for (var i = 0; i < 12; i++)
                  conversation(id: 'c-$i', peerHandle: 'peer$i'),
              ];
            final app = _App(taste: true, chats: chats);
            await app.pump(tester);

            final bar = tester.getRect(find.byType(RelayNavBar));
            expect(
              tester.getRect(find.byType(RelayFab)).bottom,
              lessThanOrEqualTo(bar.top),
            );
            await tester.drag(
              find.byType(ListView).first,
              const Offset(0, -3000),
            );
            await tester.pumpAndSettle();
            final lastRow = find.widgetWithText(RelayChatRow, '@peer11');
            expect(lastRow, findsOneWidget);
            expect(tester.getRect(lastRow).bottom, lessThanOrEqualTo(bar.top));

            await app.go(tester, AppRoutes.taste);
            expect(
              tester.getRect(find.textContaining('Memes is not open')).bottom,
              lessThanOrEqualTo(tester.getRect(find.byType(RelayNavBar)).top),
            );

            await app.go(tester, AppRoutes.you);
            await tester.drag(
              find.byType(SingleChildScrollView).last,
              const Offset(0, -3000),
            );
            await tester.pumpAndSettle();
            expect(
              tester.getRect(find.text('Sign out')).bottom,
              lessThanOrEqualTo(tester.getRect(find.byType(RelayNavBar)).top),
            );
            expect(tester.takeException(), isNull);
          },
        );
      }
    }

    for (final size in [const Size(320, 568), const Size(390, 844)]) {
      for (final scale in [1.0, 2.0]) {
        testWidgets('empty chats clear bar at $size, $scale', (tester) async {
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          tester.platformDispatcher.textScaleFactorTestValue = scale;
          addTearDown(tester.view.reset);
          addTearDown(tester.platformDispatcher.clearAllTestValues);

          final app = _App(
            taste: true,
            chats: FakeChatRepository()..conversations = [],
          );
          await app.pump(tester);
          final action = find.widgetWithText(RelayButton, 'Start a chat');
          await tester.ensureVisible(action);
          await tester.pumpAndSettle();
          expect(
            tester.getRect(action).bottom,
            lessThanOrEqualTo(tester.getRect(find.byType(RelayNavBar)).top),
          );
          expect(tester.takeException(), isNull);
        });
      }
    }

    for (final (themeName, brightness) in [
      ('light', Brightness.light),
      ('dark', Brightness.dark),
    ]) {
      testWidgets(
        'root screens meet accessibility guidelines at 200% text in $themeName',
        (tester) async {
          tester.view.physicalSize = const Size(360, 690);
          tester.view.devicePixelRatio = 1;
          tester.platformDispatcher.textScaleFactorTestValue = 2.0;
          tester.platformDispatcher.platformBrightnessTestValue = brightness;
          addTearDown(tester.view.reset);
          addTearDown(tester.platformDispatcher.clearAllTestValues);

          final app = _App(taste: true);
          await app.pump(tester);

          for (final route in [
            AppRoutes.chats,
            AppRoutes.taste,
            AppRoutes.you,
          ]) {
            await app.go(tester, route);
            expect(tester.takeException(), isNull, reason: route);
            for (final guideline in [
              androidTapTargetGuideline,
              iOSTapTargetGuideline,
              labeledTapTargetGuideline,
              textContrastGuideline,
            ]) {
              await expectLater(
                tester,
                meetsGuideline(guideline),
                reason: '$route $themeName ${guideline.description}',
              );
            }
          }
        },
      );
    }

    test('appRedirect handles taste switch and deeper /memes paths', () {
      expect(
        appRedirect(
          status: SessionStatus.signedIn,
          updateRequired: false,
          uri: Uri.parse('/memes'),
          taste: false,
        ),
        AppRoutes.chats,
      );
      expect(
        appRedirect(
          status: SessionStatus.signedIn,
          updateRequired: false,
          uri: Uri.parse('/memes/deck'),
          taste: false,
        ),
        AppRoutes.chats,
      );
      expect(
        appRedirect(
          status: SessionStatus.signedIn,
          updateRequired: false,
          uri: Uri.parse('/memes'),
          taste: true,
        ),
        isNull,
      );
      expect(
        appRedirect(
          status: SessionStatus.signedIn,
          updateRequired: false,
          uri: Uri.parse('/memes/deck/123'),
          taste: true,
        ),
        AppRoutes.taste,
      );
    });
  });
}
