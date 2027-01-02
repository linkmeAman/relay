import 'dart:async';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/auth/application/auth_providers.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/devices/data/device_models.dart';
import 'package:relay/features/devices/data/devices_repository.dart';
import 'package:relay/features/profile/data/profile_models.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/settings/data/settings_repository.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../core/ui/goldens/golden_harness.dart';
import 'chat_fakes.dart';
import 'fakes.dart';
import 'saved_messages_fake.dart';

/// The phone a screen picture is drawn on. [label] is part of the test and
/// file name, so it must stay the same for pictures to be comparable.
enum ScreenView {
  phone('392x800', Size(392, 800)),
  small('360x640', Size(360, 640)),
  smallText200('360x640_text200', Size(360, 640), textScale: 2),
  smallKeyboard('360x640_keyboard', Size(360, 640), keyboard: true);

  const ScreenView(
    this.label,
    this.size, {
    this.textScale = 1,
    this.keyboard = false,
  });

  final String label;
  final Size size;
  final double textScale;
  final bool keyboard;
}

/// The views of a critical screen without a text field.
const List<ScreenView> criticalViews = [
  ScreenView.phone,
  ScreenView.small,
  ScreenView.smallText200,
];

/// The views of a critical screen with a text field.
const List<ScreenView> criticalFieldViews = ScreenView.values;

/// One whole screen of the real app in one state.
class ScreenScene {
  const ScreenScene({
    this.location,
    this.signedIn = true,
    this.auth = FakeAuthRepository.new,
    this.chat = FakeChatRepository.new,
    this.saved = FakeSavedMessagesRepository.new,
    this.arrange,
    this.type,
    this.views = const [ScreenView.phone],
    this.overrides,
  });

  /// Pushed over the first screen (Welcome or Chats); null stays there.
  final String? location;
  final bool signedIn;
  final FakeAuthRepository Function() auth;
  final FakeChatRepository Function() chat;
  final FakeSavedMessagesRepository Function() saved;

  /// Brings the screen to its state, in every view.
  final Future<void> Function(WidgetTester tester)? arrange;

  /// Puts text in the field, only in views with a keyboard.
  final Future<void> Function(WidgetTester tester)? type;
  final List<ScreenView> views;

  /// What a feature behind a build switch needs beside the usual fakes.
  final List<Override> Function()? overrides;
}

/// Every time a picture shows. The screens read the device clock for "Today"
/// and the like, so all sample data is from a past year: such a label never
/// depends on the day the test runs.
DateTime sampleTime(int hour, int minute, {int month = 12, int day = 9}) =>
    DateTime(2020, month, day, hour, minute);

const _statusBar = 24.0;
const _gestureBar = 24.0;
const _keyboard = 280.0;

/// Declares one picture test per scene, theme and view, named
/// `<scene> <view> <theme>` and compared with
/// `screens/<theme>_<scene>_<view>.png` next to the calling test (UIA-042).
///
/// Linux owns the pictures, like the component goldens (`design/11` §9). On
/// another system the same scenes are still built and must lay out without an
/// error, but their pixels are not compared, because its anti-aliasing
/// differs.
void screenGoldens(Map<String, ScreenScene> scenes) {
  setUpAll(() async {
    await loadGoldenFonts();
    await initializeDateFormatting();
  });

  for (final MapEntry(key: name, value: scene) in scenes.entries) {
    for (final view in scene.views) {
      for (final brightness in [Brightness.light, Brightness.dark]) {
        final theme = brightness.name;
        testWidgets('$name ${view.label} $theme', (tester) async {
          await _pumpScene(tester, scene, view, brightness);
          expect(tester.takeException(), isNull);
          if (!Platform.isLinux) {
            // Never write a baseline here: only tool/linux-goldens.sh or the
            // Update goldens workflow may.
            expect(autoUpdateGoldenFiles, isFalse, reason: 'Linux owns these');
            return;
          }
          await expectLater(
            find.byType(RelayApp),
            matchesGoldenFile('screens/${theme}_${name}_${view.label}.png'),
          );
        });
      }
    }
  }
}

Future<void> _pumpScene(
  WidgetTester tester,
  ScreenScene scene,
  ScreenView view,
  Brightness brightness,
) async {
  tester.view
    ..devicePixelRatio = 1
    ..physicalSize = view.size
    ..padding = const FakeViewPadding(top: _statusBar, bottom: _gestureBar)
    ..viewPadding = const FakeViewPadding(top: _statusBar, bottom: _gestureBar);
  tester.platformDispatcher
    ..platformBrightnessTestValue = brightness
    ..textScaleFactorTestValue = view.textScale
    ..alwaysUse24HourFormatTestValue = false
    // Carets, draw-ins and transitions rest in their final frame.
    ..accessibilityFeaturesTestValue = const FakeAccessibilityFeatures(
      disableAnimations: true,
    );
  EditableText.debugDeterministicCursor = true;
  WidgetsApp.debugAllowBannerOverride = false;
  addTearDown(() {
    tester.view.reset();
    tester.platformDispatcher.clearAllTestValues();
    EditableText.debugDeterministicCursor = false;
    WidgetsApp.debugAllowBannerOverride = true;
  });

  const server = 'https://chat.example.com';
  final store = FakeSessionStore()..serverUrl = server;
  if (scene.signedIn) store.session = sampleSession(serverUrl: server);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        initialLookProvider.overrideWithValue(
          brightness == Brightness.light ? RelayLook.fresh : RelayLook.pop,
        ),
        authRepositoryProvider.overrideWithValue(scene.auth()),
        sessionStoreProvider.overrideWithValue(store),
        chatRepositoryProvider.overrideWithValue(scene.chat()),
        savedMessagesRepositoryProvider.overrideWithValue(scene.saved()),
        profileRepositoryProvider.overrideWithValue(
          FakeProfileRepository()
            ..profile = const Me(
              userId: 'user-1',
              handle: 'meera',
              email: 'meera@example.com',
            ),
        ),
        devicesRepositoryProvider.overrideWithValue(
          FakeDevicesRepository()..deviceList = _devices,
        ),
        settingsRepositoryProvider.overrideWithValue(FakeSettingsRepository()),
        mailAppAvailableProvider.overrideWith((ref) async => true),
        ...?scene.overrides?.call(),
      ],
      child: Stack(
        textDirection: TextDirection.ltr,
        children: [
          const RelayApp(),
          // Marks where the keyboard is, without drawing one.
          if (view.keyboard)
            const Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              height: _keyboard,
              child: IgnorePointer(child: ColoredBox(color: Color(0xFF8A8A8A))),
            ),
        ],
      ),
    ),
  );
  await tester.pumpAndSettle();

  if (scene.location case final location?) {
    final app = ProviderScope.containerOf(
      tester.element(find.byType(RelayApp)),
    );
    unawaited(app.read(appRouterProvider).push<void>(location));
    await tester.pumpAndSettle();
  }
  await scene.arrange?.call(tester);
  await tester.pumpAndSettle();
  if (view.keyboard) {
    await scene.type?.call(tester);
    // The keyboard comes up over the gesture bar, as on a phone.
    tester.view
      ..padding = const FakeViewPadding(top: _statusBar)
      ..viewInsets = const FakeViewPadding(bottom: _keyboard);
    await tester.pumpAndSettle();
  }
}

final List<RelayDevice> _devices = [
  const RelayDevice(
    id: 'device-1',
    platform: 'android',
    name: 'Meera phone',
    current: true,
  ),
  RelayDevice(
    id: 'device-2',
    platform: 'ios',
    name: 'Old iPhone',
    lastSeenAt: sampleTime(12, 0, month: 3, day: 3),
  ),
  RelayDevice(
    id: 'device-3',
    platform: 'android',
    name: 'Kitchen tablet',
    lastSeenAt: sampleTime(12, 0, month: 11, day: 21),
  ),
];
