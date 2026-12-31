import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/tokens/relay_size.dart';
import 'package:relay/features/profile/data/profile_models.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/fakes.dart';
import '../../../support/pump.dart';

List<Override> _overrides(FakeProfileRepository profile) => [
  profileRepositoryProvider.overrideWithValue(profile),
];

const _offlineNote = 'Offline · showing saved details';
const _updateFailedNote = "Couldn't update · showing saved details";

/// An account whose details are saved on this device under an older handle
/// than the server's, so a test can tell the two apart.
FakeProfileRepository _savedProfile({RelayErrorCode? failing}) =>
    FakeProfileRepository()
      ..saved = const Me(
        userId: 'user-1',
        handle: 'alice_saved',
        email: 'saved@example.com',
      )
      ..failure = failing == null ? null : failure(failing);

/// The text of every live region on screen by semantics node: what a screen
/// reader announces when it appears or changes.
Map<int, String> _liveRegions(WidgetTester tester) {
  final found = <int, String>{};
  void visit(SemanticsNode node) {
    final data = node.getSemanticsData();
    if (data.flagsCollection.isLiveRegion) found[node.id] = data.label;
    node.visitChildren((child) {
      visit(child);
      return true;
    });
  }

  visit(tester.getSemantics(find.byType(MaterialApp)));
  return found;
}

/// Pumps You inside a router with stand-ins for its two drill-downs.
Future<GoRouter> _pumpRouted(
  WidgetTester tester, {
  FakeProfileRepository? profile,
  bool settle = true,
}) async {
  final router = GoRouter(
    initialLocation: AppRoutes.you,
    routes: [
      GoRoute(
        path: AppRoutes.you,
        name: AppRoutes.youName,
        builder: (context, state) => const YouScreen(),
        routes: [
          GoRoute(
            path: AppRoutes.devicesSegment,
            name: AppRoutes.devicesName,
            builder: (context, state) => const Text('devices route'),
          ),
          GoRoute(
            path: AppRoutes.settingsSegment,
            name: AppRoutes.settingsName,
            builder: (context, state) => const Text('settings route'),
          ),
        ],
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: _overrides(profile ?? FakeProfileRepository()),
      child: MaterialApp.router(
        theme: AppTheme.forLook(RelayLook.fresh),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        routerConfig: router,
      ),
    ),
  );
  if (settle) {
    await tester.pumpAndSettle();
  } else {
    await tester.pump();
  }
  return router;
}

Future<void> _openSignOut(WidgetTester tester) async {
  await tester.ensureVisible(find.text('Sign out'));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Sign out'));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('you shows the handle and email from me', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const YouScreen(),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('You'), findsOneWidget);
    expect(find.text('@alice'), findsOneWidget);
    expect(find.text('alice@example.com'), findsOneWidget);
    expect(find.text('Devices'), findsOneWidget);
    expect(find.text('Settings'), findsOneWidget);
  });

  testWidgets('the header shows a hero avatar and the row subtitles', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        const YouScreen(),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    final avatar = tester.widget<RelayAvatar>(find.byType(RelayAvatar));
    expect(avatar.handle, 'alice');
    expect(avatar.size, RelayAvatarSize.hero);
    expect(find.text("Where you're signed in"), findsOneWidget);
    expect(find.text('Server, about, licenses'), findsOneWidget);
  });

  for (final (refused, answer) in [
    (false, 'Username copied.'),
    (true, "Couldn't copy username."),
  ]) {
    testWidgets('Copy username says: $answer', (tester) async {
      Object? copied;
      final messenger = tester.binding.defaultBinaryMessenger;
      messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
        if (call.method != 'Clipboard.setData') return null;
        if (refused) throw PlatformException(code: 'refused');
        copied = (call.arguments as Map)['text'];
        return null;
      });
      addTearDown(
        () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
      );
      await tester.pumpWidget(
        relayTestApp(
          const YouScreen(),
          overrides: _overrides(FakeProfileRepository()),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.widgetWithText(RelayButton, 'Copy username'));
      await tester.pump();

      // Without the @, the way New chat takes it.
      expect(copied, refused ? isNull : 'alice');
      expect(find.text(answer), findsOneWidget);
    });
  }

  testWidgets('there is nothing to copy before the account is known', (
    tester,
  ) async {
    final profile = FakeProfileRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pump();
    expect(find.text('Copy username'), findsNothing);

    profile.gate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('Copy username'), findsOneWidget);
  });

  testWidgets('the page fits a phone 320 dp wide at 200% text', (tester) async {
    tester.view.physicalSize = const Size(320, 568);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.runAsync(loadGoldenFonts);
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(FakeProfileRepository()),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  testWidgets('a short username and the email stay in one piece at 200% text '
      'on a small phone', (tester) async {
    tester.view.physicalSize = const Size(360, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.runAsync(loadGoldenFonts);

    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(
          FakeProfileRepository()
            ..profile = const Me(
              userId: 'user-1',
              handle: 'river_fox',
              email: 'river@example.com',
            ),
        ),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    final name = tester.renderObject<RenderParagraph>(find.text('@river_fox'));
    expect(
      name.size.height,
      lessThan(name.text.style!.fontSize! * doubleTextScaler.scale(1) * 2),
    );
    final email = tester.renderObject<RenderParagraph>(
      find.text('river@example.com'),
    );
    expect(
      email.size.height,
      lessThan(email.text.style!.fontSize! * doubleTextScaler.scale(1) * 2),
    );
    await tester.ensureVisible(find.text('Sign out'));
    expect(tester.takeException(), isNull);
  });

  testWidgets('you loading shows the loading state with usable rows', (
    tester,
  ) async {
    final profile = FakeProfileRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pump();

    expect(find.text('Loading your account'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.text('Devices'), findsOneWidget);

    profile.gate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('you loading shows a placeholder circle, not the account', (
    tester,
  ) async {
    final profile = FakeProfileRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pump();

    expect(find.byType(RelayAvatar), findsNothing);
    expect(find.text('@alice'), findsNothing);
    final circle = find.byWidgetPredicate(
      (widget) =>
          widget is DecoratedBox &&
          widget.decoration is BoxDecoration &&
          (widget.decoration as BoxDecoration).shape == BoxShape.circle,
    );
    expect(circle, findsOneWidget);
    expect(tester.getSize(circle), const Size.square(RelayAvatarSize.hero));

    profile.gate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('@alice'), findsOneWidget);
  });

  testWidgets('the rows navigate while the header is still loading', (
    tester,
  ) async {
    final profile = FakeProfileRepository()..gate = Completer<void>();
    final router = await _pumpRouted(tester, profile: profile, settle: false);

    await tester.tap(find.text('Devices'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.devices);
    profile.gate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('you error shows mapped text and retries', (tester) async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pumpAndSettle();

    expect(
      find.text(
        'Cannot reach the server. Check the address and your connection.',
      ),
      findsOneWidget,
    );
    expect(find.text('Settings'), findsOneWidget);

    profile.failure = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();

    expect(profile.meCalls, 2);
    expect(find.text('@alice'), findsOneWidget);
  });

  testWidgets('you error is an inline error banner above the rows', (
    tester,
  ) async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pumpAndSettle();

    final banner = tester.widget<RelayBanner>(find.byType(RelayBanner));
    expect(banner.kind, RelayBannerKind.error);
    expect(
      tester.getTopLeft(find.byType(RelayBanner)).dy,
      lessThan(tester.getTopLeft(find.text('Devices')).dy),
    );
  });

  testWidgets('a non-retryable error offers no retry', (tester) async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.unauthorized);
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pumpAndSettle();

    expect(find.byType(RelayBanner), findsOneWidget);
    expect(find.text('Retry'), findsNothing);
  });

  group('with saved details (UX-06)', () {
    testWidgets('offline shows them with a calm note and a retry', (
      tester,
    ) async {
      final profile = _savedProfile(failing: RelayErrorCode.network);
      await tester.pumpWidget(
        relayTestApp(const YouScreen(), overrides: _overrides(profile)),
      );
      await tester.pumpAndSettle();

      expect(find.text('@alice_saved'), findsOneWidget);
      expect(find.text('saved@example.com'), findsOneWidget);
      expect(find.text(_offlineNote), findsOneWidget);
      final note = tester.widget<RelayBanner>(find.byType(RelayBanner));
      expect(note.kind, RelayBannerKind.info);
      expect(
        tester.getTopLeft(find.byType(RelayBanner)).dy,
        greaterThan(tester.getBottomLeft(find.text('saved@example.com')).dy),
      );
      expect(
        tester.getBottomLeft(find.byType(RelayBanner)).dy,
        lessThan(tester.getTopLeft(find.text('Devices')).dy),
      );
      final retry = tester.getSize(find.widgetWithText(TextButton, 'Retry'));
      expect(retry.height, greaterThanOrEqualTo(RelaySize.touch));
      expect(retry.width, greaterThanOrEqualTo(RelaySize.touch));
    });

    for (final code in [
      RelayErrorCode.rateLimited,
      RelayErrorCode.internal,
      RelayErrorCode.storage,
      RelayErrorCode.unknown,
    ]) {
      testWidgets('${code.wire} says the update failed, not offline', (
        tester,
      ) async {
        await tester.pumpWidget(
          relayTestApp(
            const YouScreen(),
            overrides: _overrides(_savedProfile(failing: code)),
          ),
        );
        await tester.pumpAndSettle();

        expect(find.text('@alice_saved'), findsOneWidget);
        expect(find.text(_updateFailedNote), findsOneWidget);
        expect(find.text(_offlineNote), findsNothing);
        expect(find.text('Retry'), findsOneWidget);
      });
    }

    testWidgets('an error that cannot be retried offers no retry', (
      tester,
    ) async {
      await tester.pumpWidget(
        relayTestApp(
          const YouScreen(),
          overrides: _overrides(
            _savedProfile(failing: RelayErrorCode.invalidRequest),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('@alice_saved'), findsOneWidget);
      expect(find.text(_updateFailedNote), findsOneWidget);
      expect(find.text('Retry'), findsNothing);
    });

    for (final code in [
      RelayErrorCode.unauthorized,
      RelayErrorCode.notSignedIn,
    ]) {
      testWidgets('${code.wire} never shows them', (tester) async {
        await tester.pumpWidget(
          relayTestApp(
            const YouScreen(),
            overrides: _overrides(_savedProfile(failing: code)),
          ),
        );
        await tester.pumpAndSettle();

        expect(find.text('@alice_saved'), findsNothing);
        expect(find.text('saved@example.com'), findsNothing);
        final banner = tester.widget<RelayBanner>(find.byType(RelayBanner));
        expect(banner.kind, RelayBannerKind.error);
        expect(find.text('Retry'), findsNothing);
      });
    }

    testWidgets('they show without a note while the update runs', (
      tester,
    ) async {
      final profile = _savedProfile()..gate = Completer<void>();
      await tester.pumpWidget(
        relayTestApp(const YouScreen(), overrides: _overrides(profile)),
      );
      await tester.pump();

      expect(find.text('@alice_saved'), findsOneWidget);
      expect(find.text('Loading your account'), findsNothing);
      expect(find.byType(RelayBanner), findsNothing);

      profile.gate!.complete();
      await tester.pumpAndSettle();
      expect(find.text('@alice'), findsOneWidget);
      expect(find.text('@alice_saved'), findsNothing);
      expect(find.byType(RelayBanner), findsNothing);
    });

    testWidgets('retry keeps them on screen until the answer', (tester) async {
      final profile = _savedProfile(failing: RelayErrorCode.network);
      await tester.pumpWidget(
        relayTestApp(const YouScreen(), overrides: _overrides(profile)),
      );
      await tester.pumpAndSettle();

      profile
        ..failure = null
        ..gate = Completer<void>();
      await tester.tap(find.text('Retry'));
      await tester.pump();
      expect(profile.meCalls, 2);
      expect(find.text('@alice_saved'), findsOneWidget);
      expect(find.text(_offlineNote), findsOneWidget);

      profile.gate!.complete();
      await tester.pumpAndSettle();
      expect(find.text('@alice'), findsOneWidget);
      expect(find.byType(RelayBanner), findsNothing);
    });

    for (final (name, scaler) in [
      ('100%', TextScaler.noScaling),
      ('200%', doubleTextScaler),
    ]) {
      testWidgets('a retry leaves the note and the rows in place at $name', (
        tester,
      ) async {
        final semantics = tester.ensureSemantics();
        final profile = _savedProfile(failing: RelayErrorCode.network);
        await tester.pumpWidget(
          relayTestApp(
            const YouScreen(),
            overrides: _overrides(profile),
            textScaler: scaler,
          ),
        );
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('Retry'));
        await tester.pumpAndSettle();
        final note = tester.getRect(find.byType(RelayBanner));
        final row = tester.getTopLeft(find.text('Devices'));
        final announced = _liveRegions(tester);
        expect(announced.values, [_offlineNote]);
        final retry = find.widgetWithText(TextButton, 'Retry');
        expect(
          tester.getSemantics(retry),
          isSemantics(label: 'Retry', isButton: true, isEnabled: true),
        );

        void expectInPlace() {
          expect(tester.getRect(find.byType(RelayBanner)), note);
          expect(tester.getTopLeft(find.text('Devices')), row);
          // The same live region with the same words: a screen reader has
          // nothing to announce again.
          expect(_liveRegions(tester), announced);
        }

        profile.gate = Completer<void>();
        await tester.tap(retry);
        await tester.pump();
        expect(find.text(_offlineNote), findsOneWidget);
        expectInPlace();
        expect(
          tester.getSemantics(retry),
          isSemantics(
            label: 'Retry',
            isButton: true,
            hasEnabledState: true,
            isEnabled: false,
          ),
        );
        await tester.tap(retry, warnIfMissed: false);
        await tester.pump();
        expect(profile.meCalls, 2);

        profile.gate!.complete();
        await tester.pumpAndSettle();
        expectInPlace();
        expect(
          tester.getSemantics(retry),
          isSemantics(label: 'Retry', isButton: true, isEnabled: true),
        );
        semantics.dispose();
      });
    }

    testWidgets('they fit at 200% text on a small phone', (tester) async {
      tester.view.physicalSize = const Size(1080, 1920);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        relayTestApp(
          YouScreen(onSignOut: () {}),
          overrides: _overrides(_savedProfile(failing: RelayErrorCode.unknown)),
          textScaler: doubleTextScaler,
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text(_updateFailedNote), findsOneWidget);
      await tester.ensureVisible(find.text('Retry'));
      expect(tester.takeException(), isNull);
    });
  });

  testWidgets('a failed read of the saved details still asks the server', (
    tester,
  ) async {
    final profile = FakeProfileRepository()
      ..savedFailure = failure(RelayErrorCode.chatNotConfigured);
    await tester.pumpWidget(
      relayTestApp(const YouScreen(), overrides: _overrides(profile)),
    );
    await tester.pumpAndSettle();

    expect(profile.meCalls, 1);
    expect(find.text('@alice'), findsOneWidget);
    expect(find.byType(RelayBanner), findsNothing);
  });

  testWidgets('the rows still navigate after the header failed', (
    tester,
  ) async {
    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.network);
    final router = await _pumpRouted(tester, profile: profile);

    await tester.ensureVisible(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.settings);
  });

  testWidgets('the devices row opens devices', (tester) async {
    final router = await _pumpRouted(tester);

    await tester.tap(find.text('Devices'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.devices);
    expect(find.text('devices route'), findsOneWidget);
  });

  testWidgets('the settings row opens settings', (tester) async {
    final router = await _pumpRouted(tester);

    await tester.ensureVisible(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();

    expect(router.state.uri.path, AppRoutes.settings);
    expect(find.text('settings route'), findsOneWidget);
  });

  testWidgets('sign out action invokes onSignOut callback', (tester) async {
    var signedOut = false;
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () => signedOut = true),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.text('Sign out of this device?'), findsOneWidget);

    await tester.tap(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.widgetWithText(RelayButton, 'Sign out'),
      ),
    );
    await tester.pumpAndSettle();

    expect(signedOut, isTrue);
  });

  testWidgets('the sign-out dialog explains what happens', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    await _openSignOut(tester);

    expect(
      find.text(
        "You'll need your username and password to sign back in. "
        'Your chats stay on the server. '
        'Unsent text on this phone is removed.',
      ),
      findsOneWidget,
    );
  });

  testWidgets('cancelling sign out does nothing', (tester) async {
    var signedOut = false;
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () => signedOut = true),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(RelayButton, 'Cancel'));
    await tester.pumpAndSettle();

    expect(signedOut, isFalse);
    expect(find.text('Sign out of this device?'), findsNothing);
  });

  testWidgets('dismissing the sign-out dialog does nothing', (tester) async {
    var signedOut = false;
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () => signedOut = true),
        overrides: _overrides(FakeProfileRepository()),
      ),
    );
    await tester.pumpAndSettle();

    await _openSignOut(tester);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();

    expect(find.text('Sign out of this device?'), findsNothing);
    expect(signedOut, isFalse);
  });

  testWidgets('you fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(FakeProfileRepository()),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
  });

  testWidgets('you loading fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    final profile = FakeProfileRepository()..gate = Completer<void>();
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(profile),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pump();

    expect(find.text('Loading your account'), findsOneWidget);
    expect(tester.takeException(), isNull);
    profile.gate!.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('you error fits at 200% text', (tester) async {
    tester.view.physicalSize = const Size(1080, 2400);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);

    final profile = FakeProfileRepository()
      ..failure = failure(RelayErrorCode.network);
    await tester.pumpWidget(
      relayTestApp(
        YouScreen(onSignOut: () {}),
        overrides: _overrides(profile),
        textScaler: doubleTextScaler,
      ),
    );
    await tester.pumpAndSettle();

    expect(find.byType(RelayBanner), findsOneWidget);
    expect(tester.takeException(), isNull);
  });
}
