import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_code_field.dart';

import 'harness.dart';

void main() {
  testWidgets('replacement partial controller can complete again', (
    tester,
  ) async {
    final first = TextEditingController(text: '123456');
    final second = TextEditingController(text: '12');
    addTearDown(first.dispose);
    addTearDown(second.dispose);
    final completed = <String>[];
    Widget field(TextEditingController controller) => harness(
      RelayCodeField(
        controller: controller,
        onCompleted: completed.add,
        semanticsLabel: 'Code',
      ),
    );
    await tester.pumpWidget(field(first));
    await tester.pumpWidget(field(second));
    await tester.enterText(find.byType(TextField), '654321');
    expect(completed, ['654321']);
    first.text = '999999';
    expect(completed, ['654321']);
  });

  testWidgets('caret stops on completion and disable and resumes on editing', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    Widget field({bool enabled = true}) => harness(
      RelayCodeField(
        controller: controller,
        onCompleted: (_) {},
        semanticsLabel: 'Code',
        enabled: enabled,
      ),
    );
    await tester.pumpWidget(field());
    await tester.pump();
    final caret =
        tester
                .widget<FadeTransition>(
                  find
                      .ancestor(
                        of: find.byKey(const ValueKey('relay-code-caret')),
                        matching: find.byType(FadeTransition),
                      )
                      .first,
                )
                .opacity
            as AnimationController;
    expect(caret.isAnimating, isTrue);
    await tester.enterText(find.byType(TextField), '123456');
    await tester.pump();
    expect(caret.isAnimating, isFalse);
    await tester.enterText(find.byType(TextField), '123');
    await tester.pump();
    expect(caret.isAnimating, isTrue);
    await tester.pumpWidget(field(enabled: false));
    expect(caret.isAnimating, isFalse);
  });

  testWidgets(
    'accessible paste filters clipboard text and respects disabled state',
    (tester) async {
      final semantics = tester.ensureSemantics();
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.getData') {
            return {'text': 'Code: 482 913'};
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
      final controller = TextEditingController(text: '12');
      addTearDown(controller.dispose);
      final completed = <String>[];
      Widget field(bool enabled) => harness(
        RelayCodeField(
          controller: controller,
          onCompleted: completed.add,
          semanticsLabel: 'Code',
          enabled: enabled,
        ),
      );
      await tester.pumpWidget(field(true));
      final node = tester.getSemantics(find.bySemanticsLabel('Code'));
      final actions = node.getSemanticsData().customSemanticsActionIds!;
      final paste = actions.singleWhere(
        (id) => CustomSemanticsAction.getAction(id)?.label == 'Paste',
      );
      node.owner!.performAction(node.id, SemanticsAction.customAction, paste);
      await tester.pump();
      expect(controller.text, '482913');
      expect(completed, ['482913']);
      expect(
        tester.getSemantics(find.bySemanticsLabel('Code')).value,
        '6 of 6 digits entered',
      );
      await tester.pumpWidget(field(false));
      expect(
        tester
            .getSemantics(find.bySemanticsLabel('Code'))
            .getSemanticsData()
            .customSemanticsActionIds,
        isEmpty,
      );
      semantics.dispose();
    },
  );
}
