import 'dart:async';
import 'dart:ui' show Tristate;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/features/settings/presentation/screens/delete_account_screen.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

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
      await tester.tap(find.widgetWithText(FilledButton, 'Delete account'));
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
    await tester.tap(find.widgetWithText(FilledButton, 'Delete account'));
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
    await tester.tap(find.widgetWithText(FilledButton, 'Delete account'));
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
