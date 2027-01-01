import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/router/taste_routes.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/brand/relay_meme_icon.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_fab.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';
import 'package:relay/core/ui/tokens/relay_size.dart';
import 'package:relay/core/ui/tokens/relay_spacing.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/domain/saved_message.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/application/taste_pictures.dart';
import 'package:relay/features/taste/application/taste_unsaved.dart';
import 'package:relay/features/taste/data/taste_repository.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/screens/introduction_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_deck_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_hub_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_join_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_profile_screen.dart';
import 'package:relay/features/taste/presentation/screens/taste_settings_screen.dart';
import 'package:relay/features/taste/presentation/screens/your_taste_screen.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/introduction_watch.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/chat_fakes.dart';
import '../../support/contact_fakes.dart';
import '../../support/fakes.dart';
import '../../support/one_page.dart';
import '../../support/reminder_fakes.dart';
import '../../support/saved_messages_fake.dart';
import '../../support/taste_fakes.dart';

class _App {
  _App({
    bool? taste,
    RelayLook initialLook = RelayLook.fresh,
    bool signedIn = true,
    FakeChatRepository? chats,
    FakeAuthRepository? auth,
    FakeSessionStore? store,
    FakeTasteRepository? area,
    FakeSavedMessagesRepository? saved,
  }) : auth = auth ?? FakeAuthRepository(),
       store =
           store ??
           (FakeSessionStore()
             ..serverUrl = 'http://127.0.0.1:8080'
             ..session = signedIn ? sampleSession() : null),
       area = area ?? FakeTasteRepository(const TasteUnavailable()),
       chats = chats ?? FakeChatRepository() {
    container = ProviderContainer(
      overrides: [
        initialLookProvider.overrideWithValue(initialLook),
        if (taste != null) tasteSwitchProvider.overrideWithValue(taste),
        authRepositoryProvider.overrideWithValue(this.auth),
        sessionStoreProvider.overrideWithValue(this.store),
        chatRepositoryProvider.overrideWithValue(this.chats),
        if (saved != null)
          savedMessagesAvailableProvider.overrideWithValue(true),
        savedMessagesRepositoryProvider.overrideWithValue(
          saved ?? FakeSavedMessagesRepository(),
        ),
        contactsRepositoryProvider.overrideWithValue(FakeContactsRepository()),
        devicesRepositoryProvider.overrideWithValue(FakeDevicesRepository()),
        profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
        settingsRepositoryProvider.overrideWithValue(FakeSettingsRepository()),
        ...reminderOverrides(FakeRemindersRepository()),
        // As in bootstrap: another account, another area.
        tasteAccountProvider.overrideWith(
          (ref) => ref.watch(
            sessionControllerProvider.select(
              (session) =>
                  (session.identity?.serverUrl, session.identity?.userId),
            ),
          ),
        ),
        tasteRepositoryProvider.overrideWith((ref) {
          ref.watch(tasteAccountProvider);
          areasRead += 1;
          return this.area;
        }),
        tastePictureCheckProvider.overrideWithValue((_) async {}),
      ],
    );
  }

  final FakeAuthRepository auth;
  final FakeSessionStore store;
  final FakeChatRepository chats;

  /// The Memes area of the signed-in account.
  FakeTasteRepository area;
  int areasRead = 0;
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

  /// The app goes to the back and comes to the front again.
  Future<void> background(WidgetTester tester) async {
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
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
  for (final (size, scale) in [
    (const Size(360, 640), 1.0),
    (const Size(320, 568), 2.0),
  ]) {
    for (final taste in [false, true]) {
      testWidgets('chat actions at $size, text $scale, bar $taste', (
        tester,
      ) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearAllTestValues);
        final copied = <String>[];
        tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          (call) async {
            if (call.method == 'Clipboard.setData') {
              copied.add((call.arguments as Map)['text'] as String);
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
        final app = _App(taste: taste);
        await app.pump(tester);

        Future<void> open() async {
          await tester.longPress(find.byType(RelayChatRow));
          await tester.pumpAndSettle();
          // The sheet lies over the bar, wherever its list is scrolled to.
          expect(find.byType(RelayNavBar).hitTestable(), findsNothing);
        }

        await open();
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(find.text('Copy username'), findsNothing);
        expect(find.byType(ChatsScreen), findsOneWidget);
        expect(app.location, AppRoutes.chats);
        expect(find.byType(RelayNavBar), taste ? findsOneWidget : findsNothing);

        await open();
        final copy = find.text('Copy username').hitTestable();
        expect(copy, findsOneWidget);
        await tester.tap(copy);
        await tester.pumpAndSettle();
        expect(copied, ['alice']);
        expect(find.text('Copy username'), findsNothing);
        expect(find.byType(ChatsScreen), findsOneWidget);
        expect(app.location, AppRoutes.chats);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('hub report actions at $size, text $scale', (tester) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      tester.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      final area = FakeTasteRepository(
        const TasteUnavailable(introductionId: 'i-1'),
      );
      final app = _App(taste: true, area: area);
      await app.pump(tester);
      await app.go(tester, AppRoutes.taste);

      Future<void> open() async {
        await _tap(tester, 'Report this person');
        // The sheet lies over the bar, wherever its list is scrolled to.
        expect(find.byType(RelayNavBar).hitTestable(), findsNothing);
      }

      await open();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Why do you report this person?'), findsNothing);
      expect(find.byType(TasteHubScreen), findsOneWidget);
      expect(find.byType(RelayNavBar), findsOneWidget);
      expect(app.location, AppRoutes.taste);
      expect(area.called('report'), isEmpty);

      await open();
      final cancel = find.widgetWithText(RelayButton, 'Cancel');
      await tester.ensureVisible(cancel);
      await tester.pumpAndSettle();
      expect(cancel.hitTestable(), findsOneWidget);
      await tester.tap(cancel.hitTestable());
      await tester.pumpAndSettle();
      expect(find.text('Why do you report this person?'), findsNothing);
      expect(area.called('report'), isEmpty);

      await open();
      final reason = find.text('Something else');
      await tester.ensureVisible(reason);
      await tester.pumpAndSettle();
      expect(reason.hitTestable(), findsOneWidget);
      await tester.tap(reason.hitTestable());
      await tester.pumpAndSettle();
      final next = find.widgetWithText(RelayButton, 'Continue');
      await tester.ensureVisible(next);
      await tester.pumpAndSettle();
      expect(next.hitTestable(), findsOneWidget);
      await tester.tap(next.hitTestable());
      await tester.pumpAndSettle();
      expect(find.textContaining('Reason: Something else'), findsOneWidget);
      await _tap(tester, 'Report and block');
      expect(area.called('report'), ['report i-1 other']);
      expect(app.location, AppRoutes.taste);
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('stored look is on the first app frame', (tester) async {
    final app = _App(initialLook: RelayLook.sunset);
    addTearDown(app.container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: app.container,
        child: const RelayApp(),
      ),
    );
    final material = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(
      material.theme!.colorScheme,
      AppTheme.forLook(RelayLook.sunset).colorScheme,
    );
  });

  testWidgets('choosing a look updates the app and Fresh restores it', (
    tester,
  ) async {
    final app = _App(initialLook: RelayLook.sunset);
    await app.pump(tester);
    await app.go(tester, AppRoutes.you);
    await _tap(tester, 'Look');

    for (final look in [RelayLook.pop, RelayLook.fresh]) {
      final card = find.text(look == RelayLook.pop ? 'Pop' : 'Fresh');
      await tester.ensureVisible(card);
      await tester.pumpAndSettle();
      await tester.tap(card);
      await tester.pump();
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).theme!.colorScheme,
        AppTheme.forLook(look).colorScheme,
      );
      await tester.pumpAndSettle();
    }
  });

  for (final taste in [false, true]) {
    testWidgets('Look opens from You and Settings with taste $taste', (
      tester,
    ) async {
      final app = _App(taste: taste);
      await app.pump(tester);
      app.router.go(AppRoutes.you);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Look'));
      await tester.pumpAndSettle();
      expect(find.text('Saved on this phone only.'), findsOneWidget);
      app.router.go(AppRoutes.settings);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Look'));
      await tester.pumpAndSettle();
      expect(find.text('Saved on this phone only.'), findsOneWidget);
    });
  }

  group('two quick taps open one page', () {
    for (final (from, target, location) in [
      (AppRoutes.you, 'Saved messages', AppRoutes.savedMessages),
      (AppRoutes.you, 'Look', AppRoutes.look),
      (AppRoutes.you, 'Devices', AppRoutes.devices),
      (AppRoutes.you, 'Settings', AppRoutes.settings),
      (AppRoutes.settings, 'Look', AppRoutes.look),
      (AppRoutes.settings, 'Blocked people', AppRoutes.blockedPeople),
      (AppRoutes.settings, 'Open-source licenses', AppRoutes.licenses),
      (AppRoutes.settings, 'Delete account', AppRoutes.deleteAccount),
      (
        AppRoutes.savedMessages,
        'Keep this',
        '/conversations/c-1?${AppRoutes.messageIdParam}=m-1',
      ),
      (
        '/conversations/c-1/info',
        'Saved messages',
        '${AppRoutes.savedMessages}?${AppRoutes.conversationIdParam}=c-1',
      ),
    ]) {
      testWidgets('$target on $from', (tester) async {
        final saved = FakeSavedMessagesRepository()
          ..items.add(
            SavedMessage(
              messageId: 'm-1',
              conversationId: 'c-1',
              peerName: 'alice',
              senderIsMe: false,
              text: 'Keep this',
              sentAt: DateTime.utc(2026, 12, 20),
              savedAt: DateTime.utc(2026, 12, 21),
            ),
          );
        addTearDown(saved.changes.close);
        final app = _App(saved: saved);
        await app.pump(tester);
        await app.go(tester, from);
        await expectOnePage(tester, app.router, find.text(target), location);
      });
    }

    for (final (from, target, location) in [
      (AppRoutes.welcome, 'Create account', AppRoutes.signUp),
      (AppRoutes.welcome, 'I already have an account', AppRoutes.signIn),
      (AppRoutes.signIn, 'Forgot password?', AppRoutes.forgotPassword),
      (AppRoutes.signIn, 'Verify email', AppRoutes.verifyEmail),
    ]) {
      testWidgets('$target on $from', (tester) async {
        final app = _App(signedIn: false);
        await app.pump(tester);
        await app.go(tester, from);
        await expectOnePage(tester, app.router, find.text(target), location);
      });
    }

    final paused = tasteMember(paused: true);
    final found = tasteMember(answered: 20);
    for (final (state, access, target, location) in [
      (
        'new',
        const TasteNewcomer(),
        find.text('See how it works'),
        '/memes/join',
      ),
      ('paused', paused, find.byTooltip('Memes settings'), '/memes/settings'),
      ('paused', paused, find.text('Open Memes settings'), '/memes/settings'),
      ('paused', paused, find.text('Sort memes'), '/memes/cards'),
      ('paused', paused, find.text('Introduction'), '/memes/introduction'),
      ('paused', paused, find.text('Your taste'), '/memes/yours'),
      ('found', found, find.text('Meet Mango'), '/memes/introduction'),
      ('found', found, find.text('Sort more memes'), '/memes/cards'),
      ('matched', paused, find.text('Open Memes settings'), '/memes/settings'),
    ]) {
      testWidgets('${target.describeMatch(Plurality.one)} in Memes, $state', (
        tester,
      ) async {
        final area = FakeTasteRepository(access);
        if (state == 'matched') {
          area.introductionState = (
            introduction: tasteIntroduction(
              reply: IntroductionReply.interested,
              conversationId: 'c-1',
            ),
            reason: null,
          );
        }
        final app = _App(taste: true, area: area);
        await app.pump(tester);
        await _tap(tester, 'Memes');
        await expectOnePage(tester, app.router, target, location);
      });
    }

    testWidgets('Your profile in the Memes settings', (tester) async {
      final app = _App(taste: true, area: FakeTasteRepository(tasteMember()));
      await app.pump(tester);
      await app.go(tester, '/memes/settings');
      await expectOnePage(
        tester,
        app.router,
        find.text('Your profile'),
        '/memes/settings/profile',
      );
    });
  });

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
          () => app.router.namedLocation(TasteRoutes.hubName),
          throwsA(anything),
        );

        await app.go(tester, AppRoutes.you);
        expect(find.byType(YouScreen), findsOneWidget);
        expect(find.byType(RelayNavBar), findsNothing);
        expect(find.textContaining('Memes'), findsNothing);
        for (final title in ['Look', 'Devices', 'Settings']) {
          final row = find.widgetWithText(RelaySettingsRow, title);
          final context = tester.element(row);
          final colors = RelaySemanticColors.of(context).iconTile;
          final icon = tester.widget<Icon>(
            find.descendant(of: row, matching: find.byType(Icon)).first,
          );
          expect(icon.color, colors.on);
        }
        // Not a row among the others: its own button below them.
        expect(find.widgetWithText(RelayButton, 'Sign out'), findsOneWidget);

        await app.go(tester, AppRoutes.settings);
        expect(find.byType(SettingsScreen), findsOneWidget);
        expect(find.byType(RelayNavBar), findsNothing);
        expect(find.textContaining('Memes'), findsNothing);

        for (final path in [
          AppRoutes.taste,
          '${AppRoutes.taste}/deck',
          '${AppRoutes.taste}/join',
          '${AppRoutes.taste}/match/c-1',
          ...tastePaths,
        ]) {
          await app.go(tester, path);
          expect(app.location, AppRoutes.chats, reason: path);
        }
        await app.background(tester);
        expect(app.areasRead, 0);
        expect(app.area.calls, isEmpty);
        expect(app.container.read(tasteAccessProvider.exists), isFalse);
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
        const EdgeInsets.only(
          top: RelaySpacing.xs,
          left: RelaySpacing.lg,
          right: RelaySpacing.lg,
          // The button's own height and the space around it.
          bottom: RelaySize.fab + RelaySpacing.xl,
        ),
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
      'shows three-place bar, hides avatar on Chats, colors You rows',
      (tester) async {
        final app = _App(taste: true);
        await app.pump(tester);

        expect(find.byType(RelayNavBar), findsOneWidget);
        expect(find.byType(RelayAvatarButton), findsNothing);
        expect(find.byType(RelayMemeIcon), findsOneWidget);

        await _tap(tester, 'Memes');
        expect(app.location, AppRoutes.taste);
        expect(find.byType(TasteHubScreen), findsOneWidget);
        expect(
          find.text('Memes is not open right now. Your chats work as always.'),
          findsOneWidget,
        );

        await _tap(tester, 'You');
        expect(app.location, AppRoutes.you);
        expect(find.byType(YouScreen), findsOneWidget);
        for (final title in ['Look', 'Devices', 'Settings']) {
          final row = find.widgetWithText(RelaySettingsRow, title);
          final context = tester.element(row);
          final tile = RelaySemanticColors.of(context).iconTile;
          final icon = tester.widget<Icon>(
            find.descendant(of: row, matching: find.byType(Icon)).first,
          );
          expect(icon.color, tile.on);
          final container = tester.widget<Container>(
            find
                .ancestor(
                  of: find.byWidget(icon),
                  matching: find.byType(Container),
                )
                .first,
          );
          expect((container.decoration! as BoxDecoration).color, tile.fill);
        }

        await _tap(tester, 'Chats');
        expect(app.location, AppRoutes.chats);
      },
    );

    testWidgets('every page has its address; the rest leads to /memes', (
      tester,
    ) async {
      final app = _App(taste: true, area: FakeTasteRepository(tasteMember()));
      await app.pump(tester);
      for (final (path, page) in [
        ('/memes/cards', TasteDeckScreen),
        ('/memes/yours', YourTasteScreen),
        ('/memes/introduction', IntroductionScreen),
        ('/memes/settings', TasteSettingsScreen),
        ('/memes/settings/profile', TasteProfileScreen),
      ]) {
        await app.go(tester, path);
        expect(app.location, path);
        expect(find.byType(page), findsOneWidget, reason: path);
        expect(find.byType(RelayNavBar), findsNothing, reason: path);
      }
      for (final path in [
        '/memes/deck',
        '/memes/summary',
        '/memes/match/c-1',
        '/memes/cards/1',
        '/memes/a/b/c',
      ]) {
        await app.go(tester, path);
        expect(app.location, AppRoutes.taste, reason: path);
        expect(find.byType(TasteHubScreen), findsOneWidget, reason: path);
        expect(find.byType(RelayNavBar), findsOneWidget, reason: path);
      }

      app.area.current = const TasteNewcomer();
      await _tap(tester, 'Memes');
      await app.go(tester, '/memes/join');
      expect(find.byType(TasteJoinScreen), findsOneWidget);
      expect(find.text('Before you start'), findsOneWidget);
    });

    testWidgets('while the area is closed every page says so and loads '
        'nothing', (tester) async {
      final app = _App(taste: true);
      await app.pump(tester);
      // The app follows the unsent answers from the start; nothing else is asked.
      expect(app.area.unsent.hasListener, isTrue);
      expect(app.area.calls, isEmpty, reason: 'nobody opened Memes yet');
      for (final path in tastePaths) {
        await app.go(tester, path);
        expect(app.location, AppRoutes.taste, reason: path);
        expect(find.textContaining('Memes is not open'), findsOneWidget);
        expect(find.byType(RelayNavBar), findsOneWidget, reason: path);
      }
      expect(app.area.calls.toSet(), {'access'});
    });

    testWidgets('a member on a page when the area closes gets the first one '
        'with the bar, and a hidden page takes nobody away', (tester) async {
      for (final hidden in [false, true]) {
        final area = FakeTasteRepository(tasteMember());
        final app = _App(taste: true, area: area);
        await app.pump(tester);
        await app.go(tester, '/memes/settings');
        expect(find.byType(RelayNavBar), findsNothing);
        if (hidden) await app.go(tester, AppRoutes.chats);
        area.current = const TasteUnavailable();
        await app.container.read(tasteAccessProvider.notifier).refresh();
        await tester.pumpAndSettle();
        if (hidden) {
          expect(app.location, AppRoutes.chats);
          await _tap(tester, 'Memes');
        }
        expect(app.location, AppRoutes.taste);
        expect(find.textContaining('Memes is not open'), findsOneWidget);
        expect(find.byType(RelayNavBar), findsOneWidget);
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('Memes asks again when it is chosen, and when the app comes '
        'back while it is visible', (tester) async {
      final app = _App(taste: true);
      await app.pump(tester);
      await app.background(tester);
      expect(app.area.calls, isEmpty);

      await _tap(tester, 'Memes');
      expect(app.area.calls, ['access'], reason: 'the first visit asks once');
      app.area.current = const TasteNewcomer();
      await app.background(tester);
      expect(app.area.calls, hasLength(2));
      expect(find.text('See how it works'), findsOneWidget);

      await _tap(tester, 'Chats');
      await app.background(tester);
      expect(app.area.calls, hasLength(2), reason: 'not visible');
      app.area.current = const TasteUnavailable();
      await _tap(tester, 'Memes');
      expect(app.area.calls, hasLength(3));
      expect(find.textContaining('Memes is not open'), findsOneWidget);
      await _tap(tester, 'Memes');
      expect(app.area.calls, hasLength(4));

      app.router.push('/conversations/c-1').ignore();
      await tester.pumpAndSettle();
      await app.background(tester);
      expect(app.area.calls, hasLength(4), reason: 'a chat covers it');
    });

    testWidgets('a match found on the way back opens the ordinary chat', (
      tester,
    ) async {
      final app = _App(taste: true, area: FakeTasteRepository(tasteMember()));
      await app.pump(tester);
      await _tap(tester, 'Memes');
      expect(find.text('You and Mango both said yes'), findsNothing);
      app.area.introductionState = (
        introduction: tasteIntroduction(
          reply: IntroductionReply.interested,
          conversationId: 'c-1',
        ),
        reason: null,
      );
      await _tap(tester, 'Chats');
      await _tap(tester, 'Memes');
      expect(find.text('You and Mango both said yes'), findsOneWidget);
      await _tap(tester, 'Open the chat');
      expect(find.byType(ConversationScreen), findsOneWidget);
      expect(
        app.router.routerDelegate.currentConfiguration.last.matchedLocation,
        '/conversations/c-1',
      );
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(ChatsScreen), findsOneWidget);
      expect(app.location, AppRoutes.chats);
    });

    for (final page in ['introduction', 'cards']) {
      testWidgets(
        'after the chat was opened from the $page page, Memes is back '
        'at its first page and says who was found next',
        (tester) async {
          final app = _App(
            taste: true,
            area: FakeTasteRepository(tasteMember()),
          );
          await app.pump(tester);
          await _tap(tester, 'Memes');
          app.router.go('/memes/$page');
          await tester.pumpAndSettle();
          app.area.introductionState = (
            introduction: tasteIntroduction(
              reply: IntroductionReply.interested,
              conversationId: 'c-1',
            ),
            reason: null,
          );
          await tester.pump(IntroductionWatch.every);
          await tester.pumpAndSettle();
          if (page == 'cards') await _tap(tester, 'See');
          await _tap(tester, 'Open the chat');
          expect(find.byType(ConversationScreen), findsOneWidget);
          await tester.binding.handlePopRoute();
          await tester.pumpAndSettle();
          expect(app.location, AppRoutes.chats);

          app.area.introductionState = (
            introduction: tasteIntroduction(id: 'i-2'),
            reason: null,
          );
          await _tap(tester, 'Memes');
          expect(app.location, TasteRoutes.hub);
          expect(find.text('We found somebody'), findsOneWidget);
          expect(find.byType(IntroductionScreen), findsNothing);
        },
      );
    }

    testWidgets('Memes looks for news only while it is the place in sight', (
      tester,
    ) async {
      final app = _App(taste: true, area: FakeTasteRepository(tasteMember()));
      await app.pump(tester);
      await _tap(tester, 'Memes');
      int reads() => app.area.called('introduction').length;
      var before = reads();
      await tester.pump(IntroductionWatch.every);
      await tester.pumpAndSettle();
      expect(reads(), before + 1);

      await _tap(tester, 'Chats');
      before = reads();
      await tester.pump(const Duration(minutes: 5));
      expect(reads(), before, reason: 'another place of the bar');

      await _tap(tester, 'Memes');
      app.router.push('/conversations/c-1').ignore();
      await tester.pumpAndSettle();
      before = reads();
      await tester.pump(const Duration(minutes: 5));
      expect(reads(), before, reason: 'a chat covers it');
    });

    testWidgets('a leave of the old account says nothing to the new one', (
      tester,
    ) async {
      final old = FakeTasteRepository(tasteMember());
      final app = _App(taste: true, area: old);
      await app.pump(tester);
      await app.go(tester, '/memes/settings');
      final gate = old.gates['leave'] = Completer<void>();
      old.failures['leave'] = const RelayFailure(RelayErrorCode.network);
      await _tap(tester, 'Leave and delete my Memes data');
      await _tap(tester, 'Leave and delete');
      // Such as a tap on a notification: nothing of Memes is on the screen.
      await app.go(tester, '/conversations/c-1');
      expect(find.byType(TasteHubScreen, skipOffstage: false), findsNothing);

      app.area = FakeTasteRepository(const TasteNewcomer());
      final session = app.container.read(sessionControllerProvider.notifier);
      await session.logout();
      app.auth.loginResult = const StoredSession(
        userId: 'user-2',
        deviceId: 'device-2',
        sessionId: 'session-2',
        refreshToken: 'new-refresh',
        serverUrl: 'http://127.0.0.1:8080',
      );
      await session.login(
        serverUrl: 'http://127.0.0.1:8080',
        handle: 'other',
        password: 'password',
      );
      await tester.pumpAndSettle();
      await app.go(tester, AppRoutes.taste);
      gate.complete();
      await tester.pumpAndSettle();
      expect(app.location, AppRoutes.taste);
      expect(find.text('See how it works'), findsOneWidget);
      expect(find.byType(SnackBar), findsNothing);
      expect(app.area.called('leave'), isEmpty);
    });

    testWidgets('deeper /memes/... deep link survives session restore', (
      tester,
    ) async {
      final gate = Completer<void>();
      final auth = FakeAuthRepository()..restoreGate = gate;
      final app = _App(
        taste: true,
        auth: auth,
        area: FakeTasteRepository(tasteMember()),
      );
      await app.pump(tester, settle: false);

      app.router.go('${AppRoutes.taste}/cards');
      await tester.pump();
      expect(app.location, AppRoutes.boot);
      expect(app.areasRead, 0);

      gate.complete();
      await tester.pumpAndSettle();
      expect(app.location, '${AppRoutes.taste}/cards');
      expect(find.byType(TasteDeckScreen), findsOneWidget);
      expect(find.text('Sort memes'), findsOneWidget);
      expect(find.text('1 of 5'), findsOneWidget);
      expect(find.byType(RelayNavBar), findsNothing);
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
        AppRoutes.reminders,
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

    testWidgets('the button never covers the last chat at the end', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(420, 933);
      tester.view.devicePixelRatio = 1;
      tester.view.padding = const FakeViewPadding(top: 54, bottom: 15);
      tester.view.viewPadding = const FakeViewPadding(top: 54, bottom: 15);
      addTearDown(tester.view.reset);
      await _App(
        taste: true,
        chats: FakeChatRepository()
          ..conversations = [
            for (var i = 0; i < 14; i++)
              conversation(id: 'c-$i', peerHandle: 'peer$i', unread: 1),
          ],
      ).pump(tester);
      await tester.drag(find.byType(ListView), const Offset(0, -3000));
      await tester.pumpAndSettle();
      expect(
        tester.getRect(find.byType(RelayChatRow).last).bottom,
        lessThanOrEqualTo(tester.getRect(find.byType(RelayFab)).top),
      );
    });

    // The owner's phone, 2026-12-27: opened messages stayed unread, because the
    // pages inside the bar's shell counted as lying over the chat.
    for (final from in ['Chats', 'Memes', 'You']) {
      testWidgets('an opened chat is read, coming from $from', (tester) async {
        final chats = FakeChatRepository()
          ..conversations = [conversation(unread: 1, lastSequence: 1)]
          ..messages = {
            'c-1': [message(mine: false, sequence: 1)],
          };
        final app = _App(
          taste: true,
          chats: chats,
          area: FakeTasteRepository(tasteMember()),
        );
        await app.pump(tester);
        for (final place in ['Memes', 'You', from]) {
          await _tap(tester, place);
        }
        int badge() => tester
            .widget<RelayNavBar>(find.byType(RelayNavBar))
            .items
            .first
            .count;
        expect(badge(), 1);

        app.router.push('/conversations/c-1').ignore();
        await tester.pumpAndSettle(const Duration(milliseconds: 400));
        expect(chats.markedRead, [(conversationId: 'c-1', upTo: 1)]);
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(badge(), 0);
      });
    }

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

            // A member's page scrolls behind the bar and clear of it.
            // Nobody was found yet: then "Your taste" is the last on it.
            app.area
              ..current = tasteMember()
              ..introductionState = (
                introduction: null,
                reason: NoIntroduction.waiting,
              );
            await _tap(tester, 'Memes');
            await tester.drag(
              find.byType(ListView).last,
              const Offset(0, -3000),
            );
            await tester.pumpAndSettle();
            expect(
              tester.getRect(find.text('Your taste')).bottom,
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

          final app = _App(
            taste: true,
            initialLook: brightness == Brightness.light
                ? RelayLook.fresh
                : RelayLook.pop,
          );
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
      for (final path in tastePaths) {
        String? redirect(SessionStatus status, {bool update = false}) =>
            appRedirect(
              status: status,
              updateRequired: update,
              uri: Uri.parse(path),
              taste: true,
            );
        expect(redirect(SessionStatus.signedIn), isNull);
        expect(redirect(SessionStatus.unknown), AppRoutes.boot);
        expect(redirect(SessionStatus.restoreFailed), AppRoutes.restore);
        expect(redirect(SessionStatus.signedOut), AppRoutes.welcome);
        expect(
          redirect(SessionStatus.signedIn, update: true),
          AppRoutes.updateRequired,
        );
      }
    });
  });
}
