import 'dart:ui' show CheckedState, SemanticsAction;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_choice.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';

import 'harness.dart';

void main() {
  testWidgets('choices expose selection, draw marks and respond to taps', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    var taps = 0;
    await tester.pumpWidget(
      harness(
        Column(
          children: [
            RelayChoiceRow(label: 'Radio', selected: true, onTap: () => taps++),
            RelayChoiceRow(
              label: 'Check',
              selected: false,
              multiple: true,
              onTap: () => taps++,
            ),
            RelayChoiceChip(label: 'Chip', selected: true, onTap: () => taps++),
          ],
        ),
      ),
    );
    expect(find.byIcon(Icons.radio_button_checked), findsOneWidget);
    expect(find.byIcon(Icons.check_box_outline_blank), findsOneWidget);
    expect(find.byIcon(Icons.check_rounded), findsOneWidget);
    final material = tester.widget<Material>(
      find
          .descendant(
            of: find.byType(RelayChoiceChip),
            matching: find.byType(Material),
          )
          .first,
    );
    final scheme = schemeOf(tester, find.byType(RelayChoiceChip));
    expect(material.color, scheme.primaryContainer);
    expect(
      (material.shape! as StadiumBorder).side,
      BorderSide(color: scheme.primary, width: 2),
    );
    final radio = tester.getSemantics(find.text('Radio'));
    expect(radio.flagsCollection.isChecked, CheckedState.isTrue);
    expect(radio.flagsCollection.isInMutuallyExclusiveGroup, isTrue);
    await tester.tap(find.text('Chip'));
    expect(taps, 1);
    semantics.dispose();
  });

  testWidgets('choices and explanation fit a narrow screen at 200%', (
    tester,
  ) async {
    usePhone(tester, size: const Size(320, 640));
    await tester.pumpWidget(
      harness(
        textScaler: doubleText,
        Column(
          children: const [
            RelayChoiceRow(
              label: 'A longer choice for this setting',
              selected: true,
              onTap: noop,
            ),
            RelayChoiceChip(
              label: 'Another choice',
              selected: false,
              onTap: noop,
            ),
            RelayButton(
              label: 'Continue',
              explanation: 'You can change this later.',
              onPressed: noop,
            ),
          ],
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    expect(find.text('You can change this later.'), findsOneWidget);
    final row = tester.getRect(find.byType(RelayChoiceRow));
    final label = tester.getRect(find.text('A longer choice for this setting'));
    final mark = tester.getRect(find.byIcon(Icons.radio_button_checked));
    expect(label.width, greaterThan(250));
    expect(mark.right, closeTo(row.right - 12, 0.01));
  });

  testWidgets('button explanation shares the button semantics', (tester) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      harness(
        const RelayButton(
          label: 'Continue',
          explanation: 'You can change this later.',
          onPressed: noop,
        ),
      ),
    );
    // The merged data is what a screen reader gets: one button, label first.
    final data = tester
        .getSemantics(find.byType(RelayButton))
        .getSemanticsData();
    expect(data.label, 'Continue\nYou can change this later.');
    expect(data.flagsCollection.isButton, isTrue);
    expect(data.hasAction(SemanticsAction.tap), isTrue);
    semantics.dispose();
  });

  testWidgets('sheet keeps its end above the bottom inset and keyboard', (
    tester,
  ) async {
    usePhone(tester, size: const Size(360, 800));
    // Longer than the screen, and scrolled to its end.
    Future<void> show(double keyboard) async {
      await tester.pumpWidget(
        appHarness(
          MediaQuery(
            data: MediaQueryData(
              viewPadding: const EdgeInsets.only(bottom: 20),
              viewInsets: EdgeInsets.only(bottom: keyboard),
            ),
            child: const RelaySheetBody(
              title: 'Title',
              child: Column(
                children: [SizedBox(height: 1000), Text('Content')],
              ),
            ),
          ),
        ),
      );
      final position = tester
          .state<ScrollableState>(find.byType(Scrollable))
          .position;
      position.jumpTo(position.maxScrollExtent);
      await tester.pump();
    }

    await show(0);
    var viewport = tester.getRect(find.byType(SingleChildScrollView));
    expect(viewport.bottom, 800 - 20);
    expect(
      viewport.bottom - tester.getRect(find.text('Content')).bottom,
      24,
      reason: 'room below the last line',
    );
    await show(200);
    viewport = tester.getRect(find.byType(SingleChildScrollView));
    expect(viewport.bottom, 800 - 200);
    expect(
      viewport.bottom - tester.getRect(find.text('Content')).bottom,
      24,
      reason: 'room below the last line',
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('an expanded chip fills its place with the label in the middle', (
    tester,
  ) async {
    await tester.pumpWidget(
      harness(
        SizedBox(
          width: 200,
          child: RelayChoiceChip(
            label: 'Later',
            selected: false,
            expand: true,
            onTap: () {},
          ),
        ),
      ),
    );
    final chip = tester.getRect(find.byType(RelayChoiceChip));
    expect(chip.width, 200);
    expect(tester.getCenter(find.text('Later')).dx, chip.center.dx);
    expect(
      tester.widget<Text>(find.text('Later')).style!.fontSize,
      Theme.of(tester.element(find.text('Later')))
          .textTheme
          .labelLarge!
          .fontSize,
    );
  });
}
