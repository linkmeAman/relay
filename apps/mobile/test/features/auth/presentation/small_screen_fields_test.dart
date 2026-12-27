import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';
import 'package:relay/core/ui/components/relay_icon_button.dart';
import 'package:relay/core/ui/components/relay_text_field.dart';
import 'package:relay/features/auth/presentation/screens/forgot_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/reset_password_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/features/auth/presentation/screens/sign_up_screen.dart';
import 'package:relay/features/auth/presentation/screens/verify_email_screen.dart';

import '../../../core/ui/goldens/golden_harness.dart';
import '../../../support/fakes.dart';
import '../../../support/pump.dart';
import 'auth_test_app.dart';

/// The small phones a field must stay visible on (UID-011, WCAG 2.2 "Focus
/// Not Obscured").
enum _View {
  keyboard('keyboard', Size(360, 640), inset: 280),
  text200('200% text', Size(360, 640), scale: doubleTextScaler),
  keyboardText200(
    'keyboard and 200% text',
    Size(360, 640),
    inset: 280,
    scale: doubleTextScaler,
  ),
  landscape('landscape with keyboard', Size(640, 360), inset: 200);

  const _View(
    this.label,
    this.size, {
    this.inset = 0,
    this.scale = TextScaler.noScaling,
  });

  final String label;
  final Size size;
  final double inset;
  final TextScaler scale;
}

const _withEmail = '?email=alice@example.com';
const _verifyLabel = 'Verify email and set password';
const _wrongCode = "That code didn't work. Check it, or send a new one.";
const _tooLong = "That's too long. Use 128 characters or fewer.";
const _badHandle = 'Use 3-32 lower-case letters, numbers or underscores.';

Future<AuthTestApp> _open(
  WidgetTester tester,
  _View view,
  String location, {
  FakeAuthRepository? auth,
  bool reduced = true,
  TextScaler? scale,
}) async {
  tester.view
    ..devicePixelRatio = 1
    ..physicalSize = view.size;
  _keyboard(tester, 0);
  addTearDown(tester.view.reset);
  final app = AuthTestApp(auth: auth);
  await app.pump(
    tester,
    location: location,
    textScaler: scale ?? view.scale,
    disableAnimations: reduced,
    screens: {
      AppRoutes.signUp: (_) => const SignUpScreen(),
      AppRoutes.signIn: (_) => const SignInScreen(),
      AppRoutes.forgotPassword: (_) => const ForgotPasswordScreen(),
      AppRoutes.verifyEmail: (state) => VerifyEmailScreen(
        email: state.uri.queryParameters[AppRoutes.emailParam],
      ),
      AppRoutes.resetPassword: (state) => ResetPasswordScreen(
        email: state.uri.queryParameters[AppRoutes.emailParam],
      ),
    },
  );
  return app;
}

/// The keyboard covers the gesture bar while it is up, as on a phone.
void _keyboard(WidgetTester tester, double height) {
  final bar = height > 24 ? 0.0 : 24.0;
  tester.view
    ..padding = FakeViewPadding(top: 24, bottom: bar)
    ..viewPadding = const FakeViewPadding(top: 24, bottom: 24)
    ..viewInsets = FakeViewPadding(bottom: height);
}

/// Moves the keyboard to [to] in ten frames, as Android and iOS do, then
/// waits long enough for Flutter's 100 ms caret scroll. No pumpAndSettle: with
/// motion on, the code field's caret never rests.
Future<void> _slide(WidgetTester tester, double to) async {
  final from = tester.view.viewInsets.bottom;
  for (var i = 1; i <= 10; i++) {
    _keyboard(tester, from + (to - from) * i / 10);
    await tester.pump(const Duration(milliseconds: 16));
  }
  await _rest(tester);
}

Future<void> _rest(WidgetTester tester) async {
  for (var i = 0; i < 30; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
}

Future<void> _key(WidgetTester tester, TextInputAction action) async {
  await tester.testTextInput.receiveAction(action);
  await _rest(tester);
}

Future<void> _type(WidgetTester tester, Finder field, String text) async {
  await tester.enterText(field, text);
  await _rest(tester);
}

final Finder _boxes = find.byWidgetPredicate(
  (widget) => '${widget.runtimeType}' == '_CodeBox',
);

void _expectFocused(WidgetTester tester, Finder field) {
  final input = tester.state<EditableTextState>(
    find.descendant(of: field, matching: find.byType(EditableText)),
  );
  expect(
    input.widget.focusNode.hasPrimaryFocus,
    isTrue,
    reason: 'focus is at ${FocusManager.instance.primaryFocus}',
  );
}

/// Every one of [painted] lies inside each scroll area around it and above
/// the keyboard, and a finger on its middle, top or bottom reaches it.
void _expectVisible(WidgetTester tester, Finder painted) {
  final keyboardTop =
      tester.view.physicalSize.height - tester.view.viewInsets.bottom;
  expect(painted, findsWidgets);
  for (final element in painted.evaluate()) {
    final box = element.renderObject! as RenderBox;
    final rect = box.localToGlobal(Offset.zero) & box.size;
    var shown = Rect.fromLTRB(
      0,
      24,
      tester.view.physicalSize.width,
      keyboardTop,
    );
    for (
      var viewport = RenderAbstractViewport.maybeOf(box);
      viewport != null;
      viewport = RenderAbstractViewport.maybeOf(viewport.parent)
    ) {
      // A one-line input is a sideways scroll area of its own.
      if (viewport is! RenderBox) break;
      final area = viewport as RenderBox;
      shown = shown.intersect(area.localToGlobal(Offset.zero) & area.size);
    }
    expect(
      rect.top >= shown.top - 0.01 && rect.bottom <= shown.bottom + 0.01,
      isTrue,
      reason:
          '${element.widget.runtimeType} at ${rect.top}-${rect.bottom}, '
          'visible area ${shown.top}-${shown.bottom}',
    );
    for (final point in [
      rect.center,
      rect.topCenter + const Offset(0, 2),
      rect.bottomCenter - const Offset(0, 2),
    ]) {
      final hit = tester.hitTestOnBinding(point).path.map((e) => e.target);
      final scope =
          element.findAncestorWidgetOfExactType<RelayCodeField>() ??
          element.findAncestorWidgetOfExactType<RelayTextField>();
      final target = scope == null
          ? box
          : tester.renderObject(find.byWidget(scope));
      expect(
        hit.any((t) => t is RenderObject && _within(t, target)),
        isTrue,
        reason: 'nothing of ${element.widget.runtimeType} at $point',
      );
    }
  }
}

bool _within(RenderObject node, RenderObject target) {
  for (RenderObject? at = node; at != null; at = at.parent) {
    if (at == target) return true;
  }
  return false;
}

/// The painted box of [field], without the helper text under it.
void _expectField(WidgetTester tester, Finder field) {
  _expectFocused(tester, field);
  _expectVisible(
    tester,
    find.descendant(
      of: field,
      matching: find.byWidgetPredicate(
        (widget) => '${widget.runtimeType}' == '_BorderContainer',
      ),
    ),
  );
}

void _expectCode(WidgetTester tester) {
  _expectFocused(tester, find.byType(RelayCodeField));
  expect(_boxes, findsNWidgets(6));
  _expectVisible(tester, _boxes);
}

/// The banner lies inside the visible part of the form, or fills it from its
/// top on when it is higher.
void _expectBannerSeen(WidgetTester tester) {
  final banner = tester.getRect(find.byType(RelayBanner));
  final page = tester.getRect(
    find
        .ancestor(
          of: find.byType(AutofillGroup),
          matching: find.byType(SingleChildScrollView),
        )
        .first,
  );
  final reason = 'banner $banner, visible part $page';
  expect(banner.top, greaterThanOrEqualTo(page.top - 0.01), reason: reason);
  if (banner.height > page.height) {
    expect(banner.top, moreOrLessEquals(page.top), reason: reason);
  } else {
    expect(
      banner.bottom,
      lessThanOrEqualTo(page.bottom + 0.01),
      reason: reason,
    );
  }
}

/// The scroll position of the form, not of the footer.
ScrollPosition _form(WidgetTester tester) =>
    Scrollable.of(tester.element(find.byType(AutofillGroup).first)).position;

Finder get _newPassword => authField('Choose your password');

void main() {
  setUpAll(loadGoldenFonts);

  for (final view in _View.values) {
    group(view.label, () {
      testWidgets('sign up: username, email, password', (tester) async {
        await _open(tester, view, AppRoutes.signUp);
        await _slide(tester, view.inset);
        _expectField(tester, authField('Username'));
        await _type(tester, authField('Username'), 'alice');
        await _key(tester, TextInputAction.next);
        _expectField(tester, authField('Email'));
        await _type(tester, authField('Email'), 'alice@example.com');
        await _key(tester, TextInputAction.next);
        _expectField(tester, authField('Password'));
      });

      testWidgets('sign up: next on a wrong username stays in the field', (
        tester,
      ) async {
        await _open(tester, view, AppRoutes.signUp);
        await _slide(tester, view.inset);
        await _type(tester, authField('Username'), 'ab');
        await _key(tester, TextInputAction.next);
        expect(find.text(_badHandle), findsOneWidget);
        _expectField(tester, authField('Username'));
      });

      testWidgets('sign up: code boxes', (tester) async {
        await _open(tester, view, AppRoutes.signUp);
        await _toCode(tester);
        await _slide(tester, view.inset);
        _expectCode(tester);
      });

      testWidgets('sign up: the sixth digit moves to the password', (
        tester,
      ) async {
        await _open(tester, view, AppRoutes.signUp);
        await _toCode(tester);
        await _slide(tester, view.inset);
        await _type(tester, authCodeInput, '483920');
        _expectField(tester, _newPassword);
      });

      testWidgets('verify email: email', (tester) async {
        await _open(tester, view, AppRoutes.verifyEmail);
        await _slide(tester, view.inset);
        _expectField(tester, authField('Email'));
      });

      testWidgets('verify email: next moves to the code boxes', (tester) async {
        await _open(tester, view, AppRoutes.verifyEmail);
        await _slide(tester, view.inset);
        await _type(tester, authField('Email'), 'alice@example.com');
        await _key(tester, TextInputAction.next);
        _expectCode(tester);
      });

      testWidgets('verify email: the sixth digit moves to the password', (
        tester,
      ) async {
        await _open(tester, view, '${AppRoutes.verifyEmail}$_withEmail');
        await _slide(tester, view.inset);
        await _type(tester, authCodeInput, '483920');
        _expectField(tester, _newPassword);
      });

      testWidgets('reset password: code boxes', (tester) async {
        await _open(tester, view, '${AppRoutes.resetPassword}$_withEmail');
        await _slide(tester, view.inset);
        _expectCode(tester);
      });

      testWidgets('reset password: the sixth digit moves to the password', (
        tester,
      ) async {
        await _open(tester, view, '${AppRoutes.resetPassword}$_withEmail');
        await _slide(tester, view.inset);
        await _type(tester, authCodeInput, '483920');
        _expectField(tester, authField('New password'));
      });

      testWidgets('forgot password: email', (tester) async {
        await _open(tester, view, AppRoutes.forgotPassword);
        await _slide(tester, view.inset);
        _expectField(tester, authField('Email'));
      });

      testWidgets('sign in: username', (tester) async {
        await _open(tester, view, AppRoutes.signIn);
        await _slide(tester, view.inset);
        _expectField(tester, authField('Username'));
      });

      testWidgets('sign in: next moves to the password', (tester) async {
        await _open(tester, view, AppRoutes.signIn);
        await _slide(tester, view.inset);
        await _type(tester, authField('Username'), 'alice');
        await _key(tester, TextInputAction.next);
        _expectField(tester, authField('Password'));
      });

      testWidgets('sign in: going back shows the username', (tester) async {
        await _open(tester, view, AppRoutes.signIn);
        await _slide(tester, view.inset);
        await _type(tester, authField('Username'), 'alice');
        await _key(tester, TextInputAction.next);
        await tester.showKeyboard(authField('Username'));
        await _rest(tester);
        _expectField(tester, authField('Username'));
      });

      testWidgets('reset password: going back shows the code boxes', (
        tester,
      ) async {
        await _open(tester, view, '${AppRoutes.resetPassword}$_withEmail');
        await _slide(tester, view.inset);
        await _type(tester, authCodeInput, '483920');
        await tester.showKeyboard(authCodeInput);
        await _rest(tester);
        _expectCode(tester);
      });

      testWidgets('server sheet: address', (tester) async {
        await _open(tester, view, AppRoutes.signIn);
        await authTap(tester, find.textContaining('Server:'));
        await tester.showKeyboard(authField('Server address'));
        await _rest(tester);
        await _slide(tester, view.inset);
        _expectField(tester, authField('Server address'));
      });

      testWidgets('a wrong code shows the boxes and why', (tester) async {
        await _open(
          tester,
          view,
          '${AppRoutes.verifyEmail}$_withEmail',
          auth: FakeAuthRepository()
            ..failures['verify'] = failure(RelayErrorCode.invalidCode),
        );
        await _type(tester, authCodeInput, '483920');
        await _type(tester, _newPassword, 'chosen password');
        // Done closes the keyboard; it comes back for the refocused code.
        await _key(tester, TextInputAction.done);
        await tester.tap(authCta(_verifyLabel));
        await _rest(tester);
        await _slide(tester, view.inset);
        _expectCode(tester);
        // Boxes and text together are higher than the page in landscape.
        if (view != _View.landscape) {
          _expectVisible(tester, find.text(_wrongCode));
        }
      });

      testWidgets('a too long password shows the field and why', (
        tester,
      ) async {
        await _open(tester, view, '${AppRoutes.verifyEmail}$_withEmail');
        await _slide(tester, view.inset);
        await _type(tester, authCodeInput, '483920');
        await _type(tester, _newPassword, 'x' * 128);
        await _type(tester, _newPassword, 'x' * 129);
        _expectField(tester, _newPassword);
        if (view != _View.landscape) {
          _expectVisible(tester, find.text(_tooLong));
        }
      });
    });
  }

  for (final view in [_View.keyboard, _View.text200, _View.keyboardText200]) {
    testWidgets('${view.label}: errors on sign in keep the focused field '
        'in view', (tester) async {
      await _open(tester, view, AppRoutes.signIn);
      await _slide(tester, view.inset);
      await _type(tester, authField('Username'), 'ab');
      await _key(tester, TextInputAction.next);
      // Only the username, above the focused field, is wrong.
      await _type(tester, authField('Password'), 'password123');
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      expect(find.text(_badHandle), findsOneWidget);
      _expectField(tester, authField('Password'));
    });

    testWidgets('${view.label}: an error under the focused field is shown', (
      tester,
    ) async {
      await _open(tester, view, AppRoutes.signIn);
      await _slide(tester, view.inset);
      await _type(tester, authField('Username'), 'alice');
      await _key(tester, TextInputAction.next);
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      _expectField(tester, authField('Password'));
      _expectVisible(tester, find.text('This is required.'));
    });

    testWidgets('${view.label}: going back to a field with an error shows '
        'both', (tester) async {
      await _open(tester, view, AppRoutes.signIn);
      await _type(tester, authField('Username'), 'alice');
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      FocusManager.instance.primaryFocus?.unfocus();
      await _rest(tester);
      await tester.showKeyboard(authField('Password'));
      await _slide(tester, view.inset);
      _expectField(tester, authField('Password'));
      _expectVisible(tester, find.text('This is required.'));
    });

    testWidgets('${view.label}: an email error keeps the focused code boxes '
        'in view', (tester) async {
      await _open(tester, view, AppRoutes.verifyEmail);
      await tester.showKeyboard(authCodeInput);
      await _slide(tester, view.inset);
      tester
          .widget<TextButton>(find.widgetWithText(TextButton, 'Send me a code'))
          .onPressed!();
      await _rest(tester);
      _expectCode(tester);
    });

    for (final (name, location, label) in [
      ('sign in', AppRoutes.signIn, 'Sign in'),
      ('forgot password', AppRoutes.forgotPassword, 'Send code'),
      ('verify email', '${AppRoutes.verifyEmail}$_withEmail', _verifyLabel),
      (
        'reset password',
        '${AppRoutes.resetPassword}$_withEmail',
        'Set new password',
      ),
    ]) {
      testWidgets('${view.label}: the main button of $name is whole', (
        tester,
      ) async {
        await _open(tester, view, location);
        await _slide(tester, view.inset);
        _expectVisible(tester, authCta(label));
      });
    }
  }

  for (final view in [_View.keyboard, _View.keyboardText200]) {
    testWidgets(
      '${view.label}: forgot password stays tappable below password',
      (tester) async {
        await _open(tester, view, AppRoutes.signIn);
        await _type(tester, authField('Username'), 'alice');
        await _key(tester, TextInputAction.next);
        await _slide(tester, view.inset);
        final forgot = find.text('Forgot password?');
        _expectVisible(tester, forgot);
        await tester.tap(forgot);
        await _rest(tester);
        expect(find.byType(ForgotPasswordScreen), findsOneWidget);
      },
    );
  }

  for (final view in [_View.keyboard, _View.keyboardText200]) {
    testWidgets('${view.label}: forgot password stays under the error of an '
        'empty password', (tester) async {
      await _open(tester, view, AppRoutes.signIn);
      await _type(tester, authField('Username'), 'alice');
      await _key(tester, TextInputAction.next);
      await _slide(tester, view.inset);
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      _expectField(tester, authField('Password'));
      _expectVisible(tester, find.text('This is required.'));
      _expectVisible(tester, find.text('Forgot password?'));
    });
  }

  for (final inset in [0.0, 280.0]) {
    testWidgets('a failure on the code page is seen, keyboard '
        '${inset.round()}', (tester) async {
      final app = await _open(
        tester,
        _View.keyboard,
        AppRoutes.signUp,
        auth: FakeAuthRepository()
          ..failures['verify'] = failure(RelayErrorCode.network),
      );
      await _toCode(tester);
      await _slide(tester, inset);
      await _type(tester, authCodeInput, '483920');
      await _type(tester, _newPassword, 'chosen password');
      await tester.tap(authCta(_verifyLabel));
      await _rest(tester);
      expect(app.auth.verifyCalls, 1);
      _expectBannerSeen(tester);
      await _slide(tester, 0);
      _expectBannerSeen(tester);
    });
  }

  for (final (size, scale) in [
    (const Size(320, 640), doubleTextScaler),
    (const Size(640, 360), TextScaler.noScaling),
  ]) {
    testWidgets('a failure on sign in is seen once, '
        '${size.width.round()}x${size.height.round()} at $scale', (
      tester,
    ) async {
      final app = await _open(
        tester,
        _View.text200,
        AppRoutes.signIn,
        scale: scale,
        auth: FakeAuthRepository()
          ..failures['login'] = failure(RelayErrorCode.network),
      );
      tester.view.physicalSize = size;
      await _rest(tester);
      await _type(tester, authField('Username'), 'alice');
      await _type(tester, authField('Password'), 'password123');
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      expect(app.auth.loginCalls, 1);
      _expectBannerSeen(tester);

      // Who scrolls on is not pulled back; the next failure shows again.
      final end = _form(tester).maxScrollExtent;
      _form(tester).jumpTo(end);
      await _rest(tester);
      expect(_form(tester).pixels, end);
      // A failure of its own, as the engine sends it.
      app.auth.failures['login'] = failure(RelayErrorCode.network);
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      expect(app.auth.loginCalls, 2);
      _expectBannerSeen(tester);
    });
  }

  for (final size in [const Size(360, 640), const Size(392, 800)]) {
    for (final scale in [TextScaler.noScaling, doubleTextScaler]) {
      testWidgets('sign in, ${size.width.round()} wide at $scale: both fixed '
          'buttons are whole, the rest is at the end of the form', (
        tester,
      ) async {
        await _open(tester, _View.text200, AppRoutes.signIn, scale: scale);
        tester.view.physicalSize = size;
        await _rest(tester);
        final create = find.widgetWithText(
          RelayButton,
          'New here? Create account',
        );
        _expectVisible(tester, authCta('Sign in'));
        _expectVisible(tester, create);
        for (final label in ['Verify email', 'Server:']) {
          final action = find.ancestor(
            of: find.textContaining(label),
            matching: find.byType(RelayButton),
          );
          await tester.ensureVisible(action);
          await _rest(tester);
          _expectVisible(tester, action);
          expect(tester.getSize(action).height, greaterThanOrEqualTo(48));
        }
        // With the keyboard, "Create account" follows in the form.
        await _slide(tester, 280);
        await tester.ensureVisible(create);
        await _rest(tester);
        _expectVisible(tester, create);
      });
    }
  }

  testWidgets('sign up: the countdown stands whole right under the code', (
    tester,
  ) async {
    await _open(
      tester,
      _View.text200,
      AppRoutes.signUp,
      scale: TextScaler.noScaling,
    );
    tester.view.physicalSize = const Size(392, 800);
    await _toCode(tester);
    final countdown = find.textContaining('Resend code in');
    _expectVisible(tester, countdown);
    double top(Finder finder) => tester.getTopLeft(finder).dy;
    final order = [
      top(find.byType(RelayCodeField)),
      top(countdown),
      top(find.text('Paste')),
      top(find.text(choosePasswordNote)),
      top(_newPassword),
      top(find.text(handleNotSecuredNote)),
    ];
    expect(order, [...order]..sort());
  });

  for (final reduced in [true, false]) {
    final motion = reduced ? 'reduced motion' : 'motion on';

    testWidgets('$motion: the code boxes stay visible while the keyboard '
        'opens and digits arrive', (tester) async {
      await _open(
        tester,
        _View.keyboard,
        AppRoutes.verifyEmail,
        reduced: reduced,
      );
      // From the email: with motion on, a focused code field never settles.
      await _type(tester, authField('Email'), 'alice@example.com');
      await _key(tester, TextInputAction.next);
      await _slide(tester, 280);
      _expectCode(tester);
      for (final digits in ['4', '48', '483', '4839', '48392']) {
        await tester.enterText(authCodeInput, digits);
        await tester.pump(const Duration(milliseconds: 16));
        _expectCode(tester);
      }
      await _type(tester, authCodeInput, '483920');
      _expectField(tester, _newPassword);
    });

    for (final (name, from, to) in [
      ('opens', 0.0, 280.0),
      ('closes', 280.0, 0.0),
    ]) {
      // In landscape the field leaves the button no room over the keyboard.
      for (final view in [_View.keyboard, if (from == 0) _View.landscape]) {
        testWidgets('$motion, ${view.size.width.round()} wide: a press on the '
            'main button counts when the keyboard $name under it', (
          tester,
        ) async {
          final app = await _open(
            tester,
            view,
            AppRoutes.signIn,
            reduced: reduced,
          );
          await _type(tester, authField('Username'), 'alice');
          await _type(tester, authField('Password'), 'password123');
          final share = view.inset / 280;
          await _slide(tester, from * share);
          final button = tester.renderObject<RenderBox>(authCta('Sign in'));
          final press = await tester.startGesture(
            button.localToGlobal(button.size.center(Offset.zero)),
          );
          await _slide(tester, to * share);
          await press.up();
          await _rest(tester);
          expect(app.auth.loginCalls, 1);
        });
      }
    }

    testWidgets('$motion: a drag while the keyboard opens is not pulled back', (
      tester,
    ) async {
      await _open(
        tester,
        _View.keyboard,
        AppRoutes.verifyEmail,
        reduced: reduced,
      );
      await _type(tester, authField('Email'), 'alice@example.com');
      await _key(tester, TextInputAction.next);
      for (final height in [60.0, 120.0, 180.0]) {
        _keyboard(tester, height);
        await tester.pump(const Duration(milliseconds: 16));
      }
      final drag = await tester.startGesture(const Offset(180, 200));
      final seen = <double>[];
      for (final height in [220.0, 250.0, 280.0, 280.0, 280.0, 280.0]) {
        _keyboard(tester, height);
        await drag.moveBy(const Offset(0, -20));
        await tester.pump(const Duration(milliseconds: 16));
        seen.add(_form(tester).pixels);
      }
      await tester.pump(const Duration(milliseconds: 200));
      final held = _form(tester).pixels;
      for (var i = 1; i < seen.length; i++) {
        expect(seen[i], greaterThanOrEqualTo(seen[i - 1]), reason: '$seen');
      }
      expect(held, seen.last, reason: 'the finger rests, so does the page');
      expect(held, greaterThan(60));
      await drag.up();
    });
  }

  testWidgets('keyboard: Tab goes through the whole form, then the footer', (
    tester,
  ) async {
    await _open(tester, _View.keyboard, AppRoutes.signIn);
    await _slide(tester, 280);
    expect(await _tabStops(tester), [
      'Username',
      'Password',
      'Show password',
      'Forgot password?',
      'New here? Create account',
      'Verify email',
      startsWith('Server:'),
      'Sign in',
      'Back',
    ]);
  });

  // At 150 dp there would be room for a strip of the button, less than a touch
  // target: then nothing of the footer shows.
  for (final height in [150.0, 200.0]) {
    testWidgets('landscape: a footer without room for its button is out of '
        'reach until the keyboard closes, ${height.round()} dp', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final app = await _open(tester, _View.landscape, AppRoutes.signIn);
      await _type(tester, authField('Username'), 'alice');
      await _type(tester, authField('Password'), 'password123');
      final before = [
        for (final state in _actionStates(tester)) identityHashCode(state),
      ];
      expect(find.semantics.byLabel('Sign in'), findsOne);

      await _slide(tester, height);
      final open = await _tabStops(tester);
      expect(
        open,
        containsAll([
          'Forgot password?',
          'New here? Create account',
          'Verify email',
        ]),
        reason: 'they are part of the form',
      );
      expect(open, isNot(contains('Sign in')));
      expect(find.semantics.byLabel('Sign in'), findsNothing);
      expect(find.semantics.byLabel('Forgot password?'), findsOne);

      await _slide(tester, 0);
      expect(await _tabStops(tester), contains('Sign in'));
      expect(find.semantics.byLabel('Sign in'), findsOne);
      expect(
        [for (final state in _actionStates(tester)) identityHashCode(state)],
        before,
        reason: 'footer and form keep their state',
      );
      // Tab has scrolled the footer to its end.
      await tester.ensureVisible(authCta('Sign in'));
      await _rest(tester);
      await tester.tap(authCta('Sign in'));
      await _rest(tester);
      expect(app.auth.loginCalls, 1);
      semantics.dispose();
    });
  }

  testWidgets('landscape: where a strip of the footer would be, the form is', (
    tester,
  ) async {
    final app = await _open(tester, _View.landscape, AppRoutes.signIn);
    await _type(tester, authField('Username'), 'alice');
    await _type(tester, authField('Password'), 'password123');
    await _slide(tester, 150);
    final form = tester.renderObject<RenderBox>(
      find
          .ancestor(
            of: find.byType(AutofillGroup),
            matching: find.byType(SingleChildScrollView),
          )
          .first,
    );
    expect(
      form.localToGlobal(form.size.bottomLeft(Offset.zero)).dy,
      360 - 150,
      reason: 'the form reaches the keyboard',
    );
    final footer = tester.renderObject(
      find.widgetWithText(RelayButton, 'Sign in'),
    );
    for (var y = 82.0; y < 210; y += 4) {
      for (final target in tester.hitTestOnBinding(Offset(320, y)).path) {
        if (target.target case final RenderObject hit) {
          expect(_within(hit, footer), isFalse);
        }
      }
    }
    await tester.tapAt(const Offset(320, 190));
    await _rest(tester);
    expect(app.auth.loginCalls, 0);

    await _slide(tester, 0);
    _expectVisible(tester, authCta('Sign in'));
    await tester.tap(authCta('Sign in'));
    await _rest(tester);
    expect(app.auth.loginCalls, 1);
  });

  testWidgets('a very low page without keyboard keeps its footer in reach', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final app = await _open(tester, _View.landscape, AppRoutes.signIn);
    await _type(tester, authField('Username'), 'alice');
    await _type(tester, authField('Password'), 'password123');
    // As in a split screen: 96 dp are left, so 48 for the footer.
    tester.view.physicalSize = const Size(640, 200);
    await _rest(tester);
    expect(find.semantics.byLabel('Sign in'), findsOne);
    expect(
      await _tabStops(tester),
      containsAll([
        'Sign in',
        'New here? Create account',
        'Verify email',
        startsWith('Server:'),
      ]),
    );
    await tester.ensureVisible(authCta('Sign in'));
    await _rest(tester);
    await tester.tap(authCta('Sign in'));
    await _rest(tester);
    expect(app.auth.loginCalls, 1);
    semantics.dispose();
  });

  testWidgets('landscape: a drag closes the keyboard and the main button is '
      'back', (tester) async {
    final app = await _open(tester, _View.landscape, AppRoutes.signIn);
    await _type(tester, authField('Username'), 'alice');
    await _type(tester, authField('Password'), 'password123');
    await _slide(tester, 200);
    await tester.dragFrom(const Offset(320, 90), const Offset(0, 40));
    await _rest(tester);
    expect(tester.testTextInput.isVisible, isFalse);
    await _slide(tester, 0);
    _expectVisible(tester, authCta('Sign in'));
    await tester.tap(authCta('Sign in'));
    await _rest(tester);
    expect(app.auth.loginCalls, 1);
  });
}

/// The names of what Tab reaches, once around, from the focused control on.
Future<List<String>> _tabStops(WidgetTester tester) async {
  FocusNode at() => FocusManager.instance.primaryFocus!;
  String name(FocusNode node) {
    var name = '$node';
    node.context!.visitAncestorElements((element) {
      final found = switch (element.widget) {
        final RelayTextField field => field.label,
        final RelayButton button => button.label,
        final IconButton button => button.tooltip,
        final RelayIconButton button => button.tooltip,
        _ => null,
      };
      if (found != null) name = found;
      return found == null;
    });
    return name;
  }

  final first = at();
  final stops = <String>[];
  do {
    stops.add(name(at()));
    at().nextFocus();
    await tester.pump(const Duration(milliseconds: 16));
  } while (at() != first && stops.length < 30);
  return stops;
}

Iterable<State> _actionStates(WidgetTester tester) => [
  for (final label in ['Sign in', 'New here? Create account', 'Verify email'])
    tester.state(find.widgetWithText(RelayButton, label)),
];

/// Fills the three steps of sign-up with the keyboard's own key.
Future<void> _toCode(WidgetTester tester) async {
  await _type(tester, authField('Username'), 'alice');
  await _key(tester, TextInputAction.next);
  await _type(tester, authField('Email'), 'alice@example.com');
  await _key(tester, TextInputAction.next);
  await _type(tester, authField('Password'), 'correct horse battery');
  await _key(tester, TextInputAction.done);
  expect(find.byType(RelayCodeField), findsOneWidget);
}
