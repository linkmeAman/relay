import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/campfire_route.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/app/router/taste_routes.dart';
import 'package:relay/app/screens/boot_screen.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/application/auth_providers.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/forgot_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/restore_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_up_screen.dart';
import 'package:relay/features/auth/presentation/screens/update_required_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';
import 'package:relay/features/auth/presentation/screens/welcome_screen.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/domain/saved_message.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/presentation/screens/blocked_people_screen.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';
import 'package:relay/features/chat/presentation/screens/report_sent_screen.dart';
import 'package:relay/features/chat/presentation/screens/saved_messages_screen.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/devices/presentation/screens/devices_screen.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';
import 'package:relay/features/reminders/application/reminder_alerts.dart';
import 'package:relay/features/reminders/presentation/screens/reminders_screen.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/features/settings/presentation/screens/licenses_screen.dart';
import 'package:relay/features/settings/presentation/screens/settings_screen.dart';
import 'package:relay/features/settings/presentation/screens/delete_account_screen.dart';
import 'package:relay/features/taste/application/taste_pictures.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../support/campfire_app.dart';
import '../../support/chat_fakes.dart';
import '../../support/contact_fakes.dart';
import '../../support/fakes.dart';
import '../../support/reminder_fakes.dart';
import '../../support/saved_messages_fake.dart';
import '../../support/taste_fakes.dart';

/// Every screen the router can reach, by location, for the P8 sweeps
/// (UID-011, UID-030, UID-039).
const Map<String, String> sweepScreens = {
  'boot': AppRoutes.boot,
  'welcome': AppRoutes.welcome,
  'sign in': AppRoutes.signIn,
  'sign up': AppRoutes.signUp,
  'verify email': AppRoutes.verifyEmail,
  'forgot password': AppRoutes.forgotPassword,
  'reset password': AppRoutes.resetPassword,
  'restore': AppRoutes.restore,
  'update required': AppRoutes.updateRequired,
  'chats': AppRoutes.chats,
  'campfire': '/campfire/$campfireDailyId',
  'new chat': AppRoutes.newChat,
  'conversation': '/conversations/c-1',
  'chat info': '/conversations/c-1/info',
  'chat with a blocked person': '/conversations/c-blocked',
  'chat info of a blocked person': '/conversations/c-blocked/info',
  'chat info with Block': '/conversations/c-may-block/info',
  'chat info with Block and Report': '/conversations/c-may-report/info',
  'chat with a saved message': '/conversations/c-saved',
  'saved messages': AppRoutes.savedMessages,
  'report sent': '/conversations/c-1/reported',
  'you': AppRoutes.you,
  'devices': AppRoutes.devices,
  'settings': AppRoutes.settings,
  'licenses': AppRoutes.licenses,
  'blocked people': AppRoutes.blockedPeople,
  'delete account': AppRoutes.deleteAccount,
  'reminders': AppRoutes.reminders,
};

/// The pages of Memes, which exist only with the build switch on (ADR-066), and
/// for whom each shows.
final Map<String, (String, TasteAccess)> tasteSweepScreens = {
  'memes, closed with data left': (
    '/memes',
    const TasteUnavailable(leaveId: 'm-1', introductionId: 'i-1'),
  ),
  'memes, refused': ('/memes', const TasteRefused()),
  'memes, newcomer': ('/memes', const TasteNewcomer()),
  'memes, joining': ('/memes/join', const TasteNewcomer()),
  for (final path in tastePaths)
    if (path != '/memes/join') 'member at $path': (path, tasteMember()),
};

/// Two people, so that the filter shows, and one entry that can't be shown.
FakeSavedMessagesRepository _savedMessages() => FakeSavedMessagesRepository()
  ..items.addAll([
    for (final (id, name) in [('m-saved', 'erin'), ('m-2', 'bob')])
      SavedMessage(
        messageId: id,
        conversationId: 'c-$name',
        peerName: name,
        senderIsMe: false,
        text: 'A saved message that is long enough for more than one line',
        sentAt: DateTime.utc(2026, 9, 30),
        savedAt: DateTime.utc(2026, 10),
      ),
  ])
  ..unavailable.add(
    UnavailableSavedMessage(
      messageId: 'm-3',
      conversationId: 'c-bob',
      savedAt: DateTime.utc(2026, 10),
    ),
  );

/// Pumps [location] at a 360×690 dp phone screen with fakes, in the theme and
/// text scale the sweep asks for, with motion reduced so every animation is
/// already at rest (and the code field's caret stops blinking).
Future<GoRouter> pumpSweepScreen(
  WidgetTester tester,
  String location, {
  TextScaler textScaler = const TextScaler.linear(2),
  ThemeMode themeMode = ThemeMode.dark,
  bool disableAnimations = true,
  TasteAccess? taste,
}) async {
  tester.view.physicalSize = const Size(360, 690);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);

  final store = FakeSessionStore()..serverUrl = 'http://127.0.0.1:8080';
  final router = GoRouter(
    initialLocation: location,
    routes: [
      GoRoute(
        path: AppRoutes.boot,
        name: AppRoutes.bootName,
        builder: (context, state) => const BootScreen(),
      ),
      GoRoute(
        path: AppRoutes.welcome,
        name: AppRoutes.welcomeName,
        builder: (context, state) => const WelcomeScreen(),
      ),
      GoRoute(
        path: AppRoutes.signIn,
        name: AppRoutes.signInName,
        builder: (context, state) => const SignInScreen(),
      ),
      GoRoute(
        path: AppRoutes.signUp,
        name: AppRoutes.signUpName,
        builder: (context, state) => const SignUpScreen(),
      ),
      GoRoute(
        path: AppRoutes.verifyEmail,
        name: AppRoutes.verifyEmailName,
        builder: (context, state) => const VerifyEmailScreen(),
      ),
      GoRoute(
        path: AppRoutes.forgotPassword,
        name: AppRoutes.forgotPasswordName,
        builder: (context, state) => const ForgotPasswordScreen(),
      ),
      GoRoute(
        path: AppRoutes.resetPassword,
        name: AppRoutes.resetPasswordName,
        builder: (context, state) => const ResetPasswordScreen(),
      ),
      GoRoute(
        path: AppRoutes.restore,
        name: AppRoutes.restoreName,
        builder: (context, state) => const RestoreScreen(),
      ),
      GoRoute(
        path: AppRoutes.updateRequired,
        name: AppRoutes.updateRequiredName,
        builder: (context, state) => const UpdateRequiredScreen(),
      ),
      GoRoute(
        path: AppRoutes.chats,
        name: AppRoutes.chatsName,
        builder: (context, state) => const ChatsScreen(),
        routes: [
          GoRoute(
            path: AppRoutes.newChatSegment,
            name: AppRoutes.newChatName,
            builder: (context, state) => const NewChatScreen(),
          ),
        ],
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        builder: (context, state) => ConversationScreen(
          conversationId:
              state.pathParameters[AppRoutes.conversationIdParam] ?? 'c-1',
        ),
        routes: [
          GoRoute(
            path: AppRoutes.chatInfoSegment,
            name: AppRoutes.chatInfoName,
            builder: (context, state) => ChatInfoScreen(
              conversationId:
                  state.pathParameters[AppRoutes.conversationIdParam] ?? 'c-1',
            ),
          ),
          GoRoute(
            path: AppRoutes.reportSentSegment,
            name: AppRoutes.reportSentName,
            builder: (context, state) => const ReportSentScreen(blocked: true),
          ),
        ],
      ),
      GoRoute(
        path: AppRoutes.you,
        name: AppRoutes.youName,
        builder: (context, state) => const YouScreen(),
        routes: [
          GoRoute(
            path: AppRoutes.devicesSegment,
            name: AppRoutes.devicesName,
            builder: (context, state) => const DevicesScreen(),
          ),
          GoRoute(
            path: AppRoutes.settingsSegment,
            name: AppRoutes.settingsName,
            builder: (context, state) => const SettingsScreen(),
            routes: [
              GoRoute(
                path: AppRoutes.licensesSegment,
                name: AppRoutes.licensesName,
                builder: (context, state) => const LicensesScreen(),
              ),
              GoRoute(
                path: AppRoutes.blockedPeopleSegment,
                name: AppRoutes.blockedPeopleName,
                builder: (context, state) => const BlockedPeopleScreen(),
              ),
              GoRoute(
                path: AppRoutes.deleteAccountSegment,
                name: AppRoutes.deleteAccountName,
                builder: (context, state) =>
                    DeleteAccountScreen(onDelete: (_) async => false),
              ),
            ],
          ),
        ],
      ),
      GoRoute(
        path: AppRoutes.savedMessages,
        name: AppRoutes.savedMessagesName,
        builder: (context, state) => const SavedMessagesScreen(),
      ),
      GoRoute(
        path: AppRoutes.reminders,
        name: AppRoutes.remindersName,
        builder: (context, state) => const RemindersScreen(),
      ),
      campfireRoute(
        page: (state, child) =>
            MaterialPage<void>(key: state.pageKey, child: child),
        topBanner: SizedBox.shrink,
      ),
      if (taste != null)
        tasteRoute(
          page: (state, child) =>
              MaterialPage<void>(key: state.pageKey, child: child),
          topBanner: () => const SizedBox.shrink(),
        ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      // Nothing of the screen before stays.
      key: UniqueKey(),
      overrides: [
        ...campfireOverrides(knownCampfire(), elapsed: () => Duration.zero),
        authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
        sessionStoreProvider.overrideWithValue(store),
        chatRepositoryProvider.overrideWithValue(
          FakeChatRepository()
            ..conversations = [
              conversation(startedAt: DateTime.utc(2026, 9, 30)),
              conversation(
                id: 'c-blocked',
                peerHandle: 'bob',
                contact: blocked,
              ),
              conversation(
                id: 'c-may-block',
                peerHandle: 'carol',
                contact: mayBlock,
              ),
              conversation(
                id: 'c-may-report',
                peerHandle: 'dave',
                contact: mayReport,
              ),
              conversation(id: 'c-saved', peerHandle: 'erin'),
            ]
            ..messages = {
              'c-1': [message()],
              'c-saved': [
                message(
                  id: 'm-saved',
                  text: 'A saved message',
                  sequence: 2,
                  saved: true,
                ),
                message(
                  id: 'm-other',
                  mine: false,
                  text: 'Another message',
                  sequence: 1,
                ),
              ],
            },
        ),
        savedMessagesRepositoryProvider.overrideWithValue(_savedMessages()),
        contactsRepositoryProvider.overrideWithValue(
          FakeContactsRepository()
            ..pages = {
              null: const BlockedPeoplePage(
                people: [
                  BlockedPerson(userId: 'u-bob', handle: 'bob'),
                  BlockedPerson(userId: 'u-dave', handle: 'dave'),
                ],
                nextCursor: 'p2',
              ),
            },
        ),
        profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
        devicesRepositoryProvider.overrideWithValue(FakeDevicesRepository()),
        settingsRepositoryProvider.overrideWithValue(FakeSettingsRepository()),
        mailAppAvailableProvider.overrideWith((ref) async => false),
        openMailAppProvider.overrideWithValue(() async => false),
        ...reminderOverrides(
          FakeRemindersRepository([
            reminder('due', dueAt: DateTime(2026, 12, 30, 9)),
            reminder('next', peer: 'sam'),
            reminder('done', doneAt: DateTime(2026, 12, 30)),
          ]),
          alerts: FakeReminderAlerts(current: ReminderPermission.denied),
        ),
        if (taste != null) ...[
          ...tasteOverrides(
            FakeTasteRepository(taste)
              ..answerCards(3, likes: 2)
              ..introductionState = (
                introduction: tasteIntroduction(
                  reply: IntroductionReply.interested,
                ),
                reason: null,
              ),
          ),
          tastePictureCheckProvider.overrideWithValue((_) async {}),
        ],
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
  return router;
}

void main() {
  final themes = {'light': ThemeMode.light, 'dark': ThemeMode.dark};

  for (final MapEntry(key: themeName, value: themeMode) in themes.entries) {
    testWidgets('every screen lays out at 200% text in $themeName mode', (
      tester,
    ) async {
      for (final MapEntry(key: name, value: location) in sweepScreens.entries) {
        await pumpSweepScreen(tester, location, themeMode: themeMode);
        expect(tester.takeException(), isNull, reason: '$name overflowed');
      }
      for (final MapEntry(key: name, value: (location, access))
          in tasteSweepScreens.entries) {
        await pumpSweepScreen(
          tester,
          location,
          themeMode: themeMode,
          taste: access,
        );
        expect(tester.takeException(), isNull, reason: '$name overflowed');
      }
    });
  }

  for (final MapEntry(key: themeName, value: themeMode) in themes.entries) {
    testWidgets('every screen meets the accessibility guidelines in '
        '$themeName mode', (tester) async {
      final failed = <String>[];
      for (final (name, location, access) in <(String, String, TasteAccess?)>[
        for (final MapEntry(:key, :value) in sweepScreens.entries)
          (key, value, null),
        for (final MapEntry(:key, :value) in tasteSweepScreens.entries)
          (key, value.$1, value.$2),
      ]) {
        await pumpSweepScreen(
          tester,
          location,
          themeMode: themeMode,
          taste: access,
        );
        expect(tester.takeException(), isNull, reason: '$name overflowed');
        for (final guideline in [
          androidTapTargetGuideline,
          iOSTapTargetGuideline,
          labeledTapTargetGuideline,
          textContrastGuideline,
        ]) {
          try {
            await expectLater(tester, meetsGuideline(guideline));
          } on TestFailure {
            failed.add('$name: ${guideline.description}');
          }
        }
      }
      expect(failed, isEmpty, reason: failed.join('; '));
    });
  }

  for (final MapEntry(key: themeName, value: themeMode) in themes.entries) {
    for (final (id, name, control) in [
      ('c-1', 'the chat', null),
      ('c-blocked', 'the chat with a blocked person', 'Unblock'),
      ('c-may-block', 'the chat with Block', 'Block'),
      ('c-may-report', 'the chat with Block and Report', 'Block'),
    ]) {
      testWidgets('CI-114 $name with its options open passes the sweep in '
          '$themeName mode', (tester) async {
        await pumpSweepScreen(
          tester,
          '/conversations/$id',
          themeMode: themeMode,
        );
        await tester.tap(find.byTooltip('More chat options'));
        await tester.pumpAndSettle();
        expect(find.text('Chat options'), findsOneWidget);
        for (final text in ['Block', 'Unblock']) {
          expect(
            find.descendant(
              of: find.byType(BottomSheet),
              matching: find.text(text),
            ),
            text == control ? findsOneWidget : findsNothing,
          );
        }
        expect(tester.takeException(), isNull);
        for (final guideline in [
          androidTapTargetGuideline,
          iOSTapTargetGuideline,
          labeledTapTargetGuideline,
          textContrastGuideline,
        ]) {
          await expectLater(tester, meetsGuideline(guideline));
        }
      });
    }
  }

  for (final MapEntry(key: themeName, value: themeMode) in themes.entries) {
    for (final (text, option) in [
      ('Another message', 'Save'),
      ('A saved message', 'Remove from saved'),
    ]) {
      testWidgets('the options of a message with "$option" pass the sweep in '
          '$themeName mode', (tester) async {
        await pumpSweepScreen(
          tester,
          '/conversations/c-saved',
          themeMode: themeMode,
        );
        await tester.longPress(find.text(text));
        await tester.pumpAndSettle();
        expect(find.text(option), findsOneWidget);
        expect(tester.takeException(), isNull);
        for (final guideline in [
          androidTapTargetGuideline,
          iOSTapTargetGuideline,
          labeledTapTargetGuideline,
          textContrastGuideline,
        ]) {
          await expectLater(tester, meetsGuideline(guideline));
        }
      });
    }
  }

  testWidgets('reduced motion is on for the sweep', (tester) async {
    await pumpSweepScreen(tester, AppRoutes.welcome);
    expect(tester.takeException(), isNull);
    expect(find.byType(WelcomeScreen), findsOneWidget);
  });
}
