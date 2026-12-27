import 'dart:async';
import 'dart:ui' show Tristate;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/tokens/relay_size.dart';
import 'package:relay/features/settings/presentation/screens/delete_account_screen.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/fakes.dart';
import '../../../support/pump.dart';

/// The action is under the password, so it can be below the visible part.
Future<void> _tapDelete(WidgetTester tester) async {
  final action = find.widgetWithText(FilledButton, 'Delete account');
  await tester.ensureVisible(action);
  await tester.pump();
  await tester.tap(action);
}

void main() {
  for (final entry in <RelayErrorCode, String>{
    RelayErrorCode.invalidCredentials: 'Wrong password.',
    RelayErrorCode.deletionUnavailable:
        "This server doesn't offer account deletion.",
    RelayErrorCode.rateLimited:
        'Too many attempts. Wait a moment and try again.',
    RelayErrorCode.network:
        'Cannot reach the server. Check the address and your connection.',
  }.entries) {
    testWidgets('deletion displays ${entry.key}', (tester) async {
      final auth = FakeAuthRepository()
        ..failures['deleteAccount'] = RelayFailure(entry.key);
      await tester.pumpWidget(
        relayTestApp(DeleteAccountScreen(onDelete: auth.deleteAccount)),
      );
      await tester.enterText(find.byType(TextField), 'password');
      await tester.pump();
      await _tapDelete(tester);
      await tester.pumpAndSettle();
      expect(find.text(entry.value), findsOneWidget);
    });
  }

  testWidgets('unknown deletion can be tried again', (tester) async {
    final auth = FakeAuthRepository()..deletionResult = false;
    await tester.pumpWidget(
      relayTestApp(DeleteAccountScreen(onDelete: auth.deleteAccount)),
    );
    await tester.enterText(find.byType(TextField), 'password');
    await tester.pump();
    await _tapDelete(tester);
    await tester.pumpAndSettle();
    expect(
      find.text(
        "Relay couldn't confirm whether your account was deleted. You can try again.",
      ),
      findsOneWidget,
    );
    expect(
      tester
          .widget<FilledButton>(
            find.widgetWithText(FilledButton, 'Delete account'),
          )
          .onPressed,
      isNotNull,
    );
  });

  testWidgets('the screen says what is removed and what stays (UID-026)', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        DeleteAccountScreen(onDelete: FakeAuthRepository().deleteAccount),
      ),
    );
    for (final part in [
      'Your password, sessions, devices and their notification details are '
          'removed, and unsent text on all of them too.',
      'others see "Message deleted" from "Deleted user"',
      'The server keeps your sent messages hidden; they are not erased '
          'automatically.',
      "This can't be undone.",
    ]) {
      expect(find.textContaining(part), findsOneWidget);
    }
  });

  testWidgets('the disabled action says what is missing', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        DeleteAccountScreen(onDelete: FakeAuthRepository().deleteAccount),
      ),
    );
    const reason = 'Enter your password first.';
    expect(find.text(reason), findsOneWidget);

    await tester.enterText(find.byType(TextField), 'password');
    await tester.pump();
    expect(find.text(reason), findsNothing);
  });

  testWidgets('the order is the warning, the password, the action', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        DeleteAccountScreen(onDelete: FakeAuthRepository().deleteAccount),
      ),
    );
    final warning = find.textContaining("This can't be undone.");
    final action = find.widgetWithText(FilledButton, 'Delete account');
    final field = tester.getRect(find.byType(TextField));
    expect(field.top, greaterThan(tester.getRect(warning).bottom));
    expect(tester.getRect(action).top, greaterThan(field.bottom));
  });

  for (final (name, scaler, code) in [
    ('100%', TextScaler.noScaling, RelayErrorCode.network),
    ('200%', doubleTextScaler, RelayErrorCode.network),
    ('100%', TextScaler.noScaling, RelayErrorCode.invalidCredentials),
    ('200%', doubleTextScaler, RelayErrorCode.invalidCredentials),
  ]) {
    testWidgets('on a small phone with the keyboard open at $name text, the '
        'action can be reached and ${code.name} is in view', (tester) async {
      tester.view
        ..physicalSize = const Size(360, 640)
        ..devicePixelRatio = 1
        ..viewInsets = const FakeViewPadding(bottom: 280);
      addTearDown(tester.view.reset);
      await tester.runAsync(loadGoldenFonts);
      final auth = FakeAuthRepository()
        ..failures['deleteAccount'] = RelayFailure(code);
      await tester.pumpWidget(
        relayTestApp(
          DeleteAccountScreen(onDelete: auth.deleteAccount),
          textScaler: scaler,
        ),
      );
      await tester.enterText(find.byType(TextField), 'password');
      await tester.pumpAndSettle();

      final action = find.widgetWithText(FilledButton, 'Delete account');
      await tester.ensureVisible(action);
      await tester.pumpAndSettle();
      expect(tester.getRect(action).bottom, lessThanOrEqualTo(640 - 280));
      await tester.tap(action);
      await tester.pumpAndSettle();

      expect(auth.deletionCalls, 1);
      final wrong = code == RelayErrorCode.invalidCredentials;
      final message = wrong
          ? find.text('Wrong password.')
          : find.byType(RelayBanner);
      final failure = tester.getRect(message);
      expect(failure.top, greaterThanOrEqualTo(RelaySize.appBar));
      expect(failure.bottom, lessThanOrEqualTo(640 - 280));
      expect(failure.top, lessThan(tester.getRect(action).top));
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('the action is disabled and announces progress while waiting', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final gate = Completer<void>();
    final auth = FakeAuthRepository()
      ..deletionGate = gate
      ..deletionResult = false;
    await tester.pumpWidget(
      relayTestApp(DeleteAccountScreen(onDelete: auth.deleteAccount)),
    );
    await tester.enterText(find.byType(TextField), 'password');
    await tester.pump();
    await _tapDelete(tester);
    await tester.pump();
    final button = find.byType(RelayButton);
    expect(tester.widget<RelayButton>(button).loading, isTrue);
    final progress = find.descendant(
      of: button,
      matching: find.byWidgetPredicate(
        (widget) =>
            widget is Semantics && widget.properties.value == 'In progress',
      ),
    );
    final node = tester.getSemantics(progress);
    expect(node.label, 'Delete account');
    expect(node.value, 'In progress');
    expect(node.flagsCollection.isEnabled, Tristate.isFalse);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(auth.deletionCalls, 1);
    gate.complete();
    await tester.pumpAndSettle();
    semantics.dispose();
  });

  testWidgets('double tap sends one deletion request', (tester) async {
    final gate = Completer<void>();
    final auth = FakeAuthRepository()
      ..deletionGate = gate
      ..deletionResult = false;
    await tester.pumpWidget(
      relayTestApp(DeleteAccountScreen(onDelete: auth.deleteAccount)),
    );
    await tester.enterText(find.byType(TextField), 'password');
    await tester.pump();
    final button = find.widgetWithText(FilledButton, 'Delete account');
    await tester.ensureVisible(button);
    await tester.tap(button);
    await tester.tap(button);
    await tester.pump();
    expect(auth.deletionCalls, 1);
    gate.complete();
    await tester.pumpAndSettle();
  });

  testWidgets('password is empty when the screen is opened again', (
    tester,
  ) async {
    final auth = FakeAuthRepository();
    await tester.pumpWidget(
      relayTestApp(DeleteAccountScreen(onDelete: auth.deleteAccount)),
    );
    await tester.enterText(find.byType(TextField), 'password');
    await tester.pumpWidget(relayTestApp(const SizedBox()));
    await tester.pumpWidget(
      relayTestApp(DeleteAccountScreen(onDelete: auth.deleteAccount)),
    );
    expect(
      tester.widget<TextField>(find.byType(TextField)).controller!.text,
      isEmpty,
    );
  });

  testWidgets(
    'password remains reachable on a small phone with large text and keyboard',
    (tester) async {
      tester.view.physicalSize = const Size(320, 568);
      tester.view.devicePixelRatio = 1;
      tester.view.viewInsets = const FakeViewPadding(bottom: 250);
      addTearDown(tester.view.reset);
      final auth = FakeAuthRepository();
      await tester.pumpWidget(
        relayTestApp(
          DeleteAccountScreen(onDelete: auth.deleteAccount),
          textScaler: const TextScaler.linear(2),
        ),
      );
      await tester.ensureVisible(find.byType(TextField));
      await tester.enterText(find.byType(TextField), 'password');
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(find.text('password'), findsOneWidget);
    },
  );
}
