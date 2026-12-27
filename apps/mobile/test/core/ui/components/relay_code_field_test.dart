import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';
import 'package:relay/core/ui/motion/relay_shake.dart';
import 'package:relay/core/ui/theme/app_theme.dart';

Widget _app(
  Widget child, {
  bool reduceMotion = false,
  TextScaler textScaler = TextScaler.noScaling,
  double width = 400,
}) {
  return MaterialApp(
    theme: AppTheme.forLook(RelayLook.fresh),
    localizationsDelegates: AppLocalizations.localizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    builder: (context, inner) => MediaQuery(
      data: MediaQuery.of(context)
          .copyWith(disableAnimations: reduceMotion, textScaler: textScaler),
      child: inner!,
    ),
    home: Scaffold(
      body: Center(
        child: SizedBox(width: width, child: child),
      ),
    ),
  );
}

class _Harness {
  final controller = TextEditingController();
  final completions = <String>[];

  Widget field({String? error, bool enabled = true, bool autofocus = true}) =>
      RelayCodeField(
        controller: controller,
        onCompleted: completions.add,
        error: error,
        enabled: enabled,
        autofocus: autofocus,
        semanticsLabel: '6-digit code',
      );
}

Finder get _input => find.descendant(
  of: find.byType(RelayCodeField),
  matching: find.byType(TextField),
);

/// The painted boxes: the containers with a rounded border.
List<BoxDecoration> _boxes(WidgetTester tester) => tester
    .widgetList<Container>(
      find.descendant(
        of: find.byType(RelayCodeField),
        matching: find.byType(Container),
      ),
    )
    .map((box) => box.decoration)
    .whereType<BoxDecoration>()
    .where((decoration) => decoration.border != null)
    .toList();

void main() {
  testWidgets('one real text field, not six', (tester) async {
    final harness = _Harness();
    await tester.pumpWidget(_app(harness.field()));
    expect(_input, findsOneWidget);
    expect(_boxes(tester), hasLength(6));
    final field = tester.widget<TextField>(_input);
    expect(field.keyboardType, TextInputType.number);
    expect(field.autofillHints, [AutofillHints.oneTimeCode]);
  });

  group('paste and autofill', () {
    testWidgets('keeps the first six digits of any pasted text', (
      tester,
    ) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, 'Your Relay code: 482 913. Ignore 77');
      await tester.pump();
      expect(harness.controller.text, '482913');
      expect(harness.completions, ['482913']);
    });

    testWidgets('a paste over a partial code replaces it', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, '12');
      await tester.pump();
      harness.controller.value = harness.controller.value;
      await tester.enterText(_input, '12 code 654321');
      await tester.pump();
      expect(harness.controller.text, hasLength(6));
      expect(harness.controller.text, matches(RegExp(r'^\d{6}$')));
    });

    testWidgets('letters are dropped', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, 'a1b2c');
      await tester.pump();
      expect(harness.controller.text, '12');
      expect(harness.completions, isEmpty);
    });

    test('the formatter keeps the first six digits of a long paste', () {
      final formatter = RelayCodeFormatter(6);
      final result = formatter.formatEditUpdate(
        const TextEditingValue(
          text: '9',
          selection: TextSelection.collapsed(offset: 1),
        ),
        const TextEditingValue(
          text: '9Code 123-456-789',
          selection: TextSelection.collapsed(offset: 17),
        ),
      );
      expect(result.text, '123456');
      expect(result.selection, const TextSelection.collapsed(offset: 6));
    });
  });

  group('backspace', () {
    testWidgets('on the empty next box it deletes the previous digit', (
      tester,
    ) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, '123');
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(harness.controller.text, '12');
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(harness.controller.text, '1');
    });

    testWidgets('a moved caret still deletes the last digit', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, '1234');
      await tester.pump();
      harness.controller.selection = const TextSelection.collapsed(offset: 1);
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(harness.controller.text, '123');
    });
  });

  group('onCompleted', () {
    testWidgets('fires once when the sixth digit arrives', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      for (final partial in ['1', '12', '123', '1234', '12345']) {
        await tester.enterText(_input, partial);
        await tester.pump();
      }
      expect(harness.completions, isEmpty);
      await tester.enterText(_input, '123456');
      await tester.pump();
      expect(harness.completions, ['123456']);

      await tester.enterText(_input, '1234567');
      await tester.pump();
      await tester.pumpWidget(_app(harness.field()));
      expect(harness.controller.text, '123456');
      expect(harness.completions, ['123456']);
    });

    testWidgets('fires again only after a digit is removed and retyped', (
      tester,
    ) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, '123456');
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      await tester.pump();
      expect(harness.controller.text, '12345');
      await tester.enterText(_input, '123450');
      await tester.pump();
      expect(harness.completions, ['123456', '123450']);
    });

    testWidgets('a disabled field takes no input', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field(enabled: false)));
      expect(tester.widget<TextField>(_input).enabled, isFalse);
    });
  });

  group('semantics', () {
    testWidgets('one node with the label and the progress value', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, '482');
      await tester.pump();

      final node = tester.getSemantics(find.bySemanticsLabel('6-digit code'));
      expect(node.value, '3 of 6 digits entered');
      expect(node.flagsCollection.isTextField, isTrue);
      expect(find.bySemanticsLabel('4'), findsNothing);
      expect(find.bySemanticsLabel(RegExp('482')), findsNothing);
      expect(node.value, isNot(contains('482')));
      semantics.dispose();
    });

    testWidgets('the error row is a live region with an icon and text', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      final harness = _Harness();
      await tester.pumpWidget(
        _app(harness.field(error: "That code didn't match.")),
      );
      expect(find.text("That code didn't match."), findsOneWidget);
      expect(find.byIcon(Icons.error_rounded), findsOneWidget);
      final row = tester.getSemantics(find.text("That code didn't match."));
      expect(row.flagsCollection.isLiveRegion, isTrue);
      semantics.dispose();
    });
  });

  group('states', () {
    testWidgets('the next box is active with a 2 dp primary border', (
      tester,
    ) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.enterText(_input, '12');
      await tester.pump();
      final scheme = AppTheme.forLook(RelayLook.fresh).colorScheme;
      final borders = _boxes(tester)
          .map((box) => (box.border! as Border).top)
          .toList();
      expect(borders[2].color, scheme.primary);
      expect(borders[2].width, 2);
      expect(borders[0].color, scheme.outline);
      expect(borders[0].width, 1);
      expect(find.byKey(const ValueKey('relay-code-caret')), findsOneWidget);
    });

    testWidgets('an error outlines every box in error', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field(error: 'Wrong code')));
      final scheme = AppTheme.forLook(RelayLook.fresh).colorScheme;
      for (final box in _boxes(tester)) {
        expect((box.border! as Border).top.color, scheme.error);
      }
    });

    testWidgets('a new error shakes the boxes', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      await tester.pumpWidget(_app(harness.field(error: 'Wrong code')));
      await tester.pump();
      final shake = tester.state<RelayShakeState>(find.byType(RelayShake));
      expect(shake.isShaking, isTrue);
      await tester.pump(const Duration(milliseconds: 300));
      await tester.pump(const Duration(milliseconds: 16));
      expect(shake.isShaking, isFalse);
    });
  });

  group('reduced motion (UID-012)', () {
    testWidgets('the error is an instant highlight, no shake', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field(), reduceMotion: true));
      await tester.pumpWidget(
        _app(harness.field(error: 'Wrong code'), reduceMotion: true),
      );
      await tester.pump();
      final shake = tester.state<RelayShakeState>(find.byType(RelayShake));
      expect(shake.isShaking, isFalse);
      final scheme = AppTheme.forLook(RelayLook.fresh).colorScheme;
      expect((_boxes(tester).first.border! as Border).top.color, scheme.error);
    });

    testWidgets('the caret is static', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field(), reduceMotion: true));
      await tester.pump();
      final caret = tester.widget<FadeTransition>(
        find
            .ancestor(
              of: find.byKey(const ValueKey('relay-code-caret')),
              matching: find.byType(FadeTransition),
            )
            .first,
      );
      final before = caret.opacity.value;
      await tester.pump(const Duration(milliseconds: 500));
      expect(caret.opacity.value, before);
      expect(before, 1);
      expect(tester.hasRunningAnimations, isFalse);
    });
  });

  group('layout (UID-011)', () {
    testWidgets('boxes are 48 x 56 dp with room to spare', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(_app(harness.field()));
      final box = find
          .descendant(
            of: find.byType(RelayCodeField),
            matching: find.byType(Container),
          )
          .first;
      expect(tester.getSize(box), const Size(48, 56));
    });

    testWidgets('fits a narrow width at 200% text', (tester) async {
      final harness = _Harness();
      await tester.pumpWidget(
        _app(
          harness.field(error: "That code didn't match. Check the email."),
          textScaler: const TextScaler.linear(2),
          width: 280,
        ),
      );
      await tester.enterText(_input, '482913');
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(_boxes(tester), hasLength(6));
    });
  });
}
