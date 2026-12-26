import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_text_field.dart';

import 'harness.dart';

void main() {
  for (final (externalFocus, obscure, lines) in [
    (false, false, 1),
    (true, false, 1),
    (false, true, 1),
    (true, false, 3),
  ]) {
    testWidgets(
      'keeps input when error changes: $externalFocus $obscure $lines',
      (tester) async {
        final controller = TextEditingController();
        final focus = FocusNode();
        addTearDown(controller.dispose);
        addTearDown(focus.dispose);
        await tester.pumpWidget(
          harness(
            StatefulBuilder(
              builder: (context, setState) => RelayTextField(
                label: 'Field',
                helper: 'Help',
                controller: controller,
                focusNode: externalFocus ? focus : null,
                obscureText: obscure,
                showPasswordLabel: 'Show',
                hidePasswordLabel: 'Hide',
                maxLines: lines,
                error: controller.text.length == 2 ? 'Error' : null,
                onChanged: (_) => setState(() {}),
              ),
            ),
          ),
        );
        await tester.showKeyboard(find.byType(TextField));
        final editable = tester.state<EditableTextState>(
          find.byType(EditableText),
        );
        for (final text in ['a', 'ab', 'abc']) {
          final value = TextEditingValue(
            text: text,
            selection: TextSelection.collapsed(offset: text.length),
            composing: TextRange(start: 0, end: text.length),
          );
          tester.testTextInput.updateEditingValue(value);
          await tester.pump();
          expect(
            find.text('Error'),
            text.length == 2 ? findsOneWidget : findsNothing,
          );
          await tester.pumpAndSettle();
          expect(
            find.text('Help'),
            text.length == 2 ? findsNothing : findsOneWidget,
          );
          expect(
            tester.state<EditableTextState>(find.byType(EditableText)),
            same(editable),
          );
          expect(
            tester
                .widget<EditableText>(find.byType(EditableText))
                .focusNode
                .hasFocus,
            isTrue,
          );
          expect(tester.testTextInput.isVisible, isTrue);
          expect(controller.selection, value.selection);
          expect(controller.value.composing, value.composing);
        }
      },
    );
  }

  for (final layout in ['width-tight', 'loose', 'unbounded', 'row', 'column']) {
    testWidgets(
      'error-free field keeps its original size in $layout constraints',
      (tester) async {
        final controller = TextEditingController();
        addTearDown(controller.dispose);
        Widget place(Widget child) => switch (layout) {
          'width-tight' => Center(child: SizedBox(width: 280, child: child)),
          'loose' => Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 280, maxHeight: 100),
              child: child,
            ),
          ),
          'unbounded' => SingleChildScrollView(child: child),
          'row' => Row(
            children: [
              Expanded(child: child),
              const SizedBox(width: 20),
            ],
          ),
          _ => Column(children: [child]),
        };
        await tester.pumpWidget(
          harness(
            place(RelayTextField(label: 'Field', controller: controller)),
          ),
        );
        final originalField = tester.widget<TextField>(find.byType(TextField));
        final actual = tester.getSize(find.byType(TextField));
        final outer = tester.getSize(find.byType(RelayTextField));
        await tester.pumpWidget(harness(place(originalField)));
        expect(actual, tester.getSize(find.byType(TextField)));
        expect(outer, tester.getSize(find.byType(TextField)));
        expect(tester.takeException(), isNull);
      },
    );
  }

  for (final error in [null, 'Error']) {
    testWidgets('field supports intrinsic height with error: $error', (
      tester,
    ) async {
      final controller = TextEditingController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(
        harness(
          Center(
            child: SizedBox(
              width: 280,
              child: IntrinsicHeight(
                child: RelayTextField(
                  label: 'Field',
                  controller: controller,
                  error: error,
                ),
              ),
            ),
          ),
        ),
      );
      expect(find.byType(TextField), findsOneWidget);
      expect(find.text('Error'), error == null ? findsNothing : findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }
}
