import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_feature_icon.dart';
import 'package:relay/core/ui/components/relay_hero.dart';
import 'package:relay/core/ui/components/relay_journey.dart';
import 'package:relay/core/ui/components/relay_step_header.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';

import 'harness.dart';

void main() {
  testWidgets('on a hero the focus ring and an outlined button can be seen', (
    tester,
  ) async {
    late BuildContext outside;
    late BuildContext inside;
    await tester.pumpWidget(
      harness(
        Builder(
          builder: (context) {
            outside = context;
            return RelayHero(
              colors: RelaySemanticColors.of(context).areaYou,
              child: Builder(
                builder: (context) {
                  inside = context;
                  return const RelayButton(
                    label: 'Copy',
                    variant: RelayButtonVariant.outlined,
                    onPressed: _nothing,
                  );
                },
              ),
            );
          },
        ),
      ),
    );
    final colors = RelaySemanticColors.of(outside);
    expect(RelaySemanticColors.of(inside).focusRing, colors.areaYou.on);
    expect(RelaySemanticColors.of(inside).areaYou, colors.areaYou);
    expect(IconTheme.of(inside).color, colors.areaYou.on);
    final button = tester.widget<Material>(
      find.descendant(
        of: find.byType(OutlinedButton),
        matching: find.byType(Material),
      ),
    );
    final scheme = Theme.of(outside).colorScheme;
    expect(button.color, scheme.surfaceContainerLow);
    expect(button.textStyle?.color, scheme.onSurface);
  });

  testWidgets('hero and feature tile use their supplied colours', (
    tester,
  ) async {
    await tester.pumpWidget(
      harness(
        Builder(
          builder: (context) {
            final colors = RelaySemanticColors.of(context);
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                RelayHero(colors: colors.areaYou, child: const Text('You')),
                RelayFeatureIcon(icon: Icons.person, colors: colors.stepDone),
              ],
            );
          },
        ),
      ),
    );
    final context = tester.element(find.byType(RelayHero));
    final colors = RelaySemanticColors.of(context);
    final hero = tester.widget<Container>(
      find
          .descendant(
            of: find.byType(RelayHero),
            matching: find.byType(Container),
          )
          .first,
    );
    expect((hero.decoration! as BoxDecoration).gradient!.colors, [
      colors.areaYou.fill,
      colors.areaYou.fillEnd,
    ]);
    final tile = find.descendant(
      of: find.byType(RelayFeatureIcon),
      matching: find.byType(Container),
    );
    expect(tester.getSize(tile), const Size(56, 56));
    expect(
      tester.getTopLeft(tile).dx,
      tester.getTopLeft(find.byType(RelayFeatureIcon)).dx,
    );
    expect(
      tester.widget<Icon>(find.byIcon(Icons.person)).color,
      colors.stepDone.on,
    );
  });

  testWidgets('journey describes every state and stacks at large text', (
    tester,
  ) async {
    usePhone(tester);
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      harness(
        textScaler: doubleText,
        const RelayJourney(
          steps: ['Sort memes', 'We look', 'Meet'],
          step: 2,
          doneLabel: 'Done',
          nowLabel: 'Current',
          upcomingLabel: 'Upcoming',
        ),
      ),
    );
    expect(find.bySemanticsLabel('Sort memes, Done'), findsOneWidget);
    expect(find.bySemanticsLabel('We look, Current'), findsOneWidget);
    expect(find.bySemanticsLabel('Meet, Upcoming'), findsOneWidget);
    expect(
      tester.getTopLeft(find.text('Sort memes')).dy,
      lessThan(tester.getTopLeft(find.text('We look')).dy),
    );
    expect(
      tester.getTopLeft(find.text('We look')).dy,
      lessThan(tester.getTopLeft(find.text('Meet')).dy),
    );
    expect(tester.takeException(), isNull);
    semantics.dispose();
  });

  testWidgets('feature icon keeps its size in a tall row and a tight box', (
    tester,
  ) async {
    Widget icon() => Builder(
      builder: (context) => RelayFeatureIcon(
        icon: Icons.person,
        colors: RelaySemanticColors.of(context).stepNow,
      ),
    );
    final tile = find.descendant(
      of: find.byType(RelayFeatureIcon),
      matching: find.byType(Container),
    );
    for (final parent in [
      Row(children: [icon()]),
      SizedBox(width: 200, height: 200, child: icon()),
    ]) {
      await tester.pumpWidget(harness(scroll: false, parent));
      expect(tester.getSize(tile), const Size(56, 56));
      expect(tester.getTopLeft(tile).dx, 0);
    }
    await tester.pumpWidget(harness(scroll: false, Row(children: [icon()])));
    expect(tester.getSize(find.byType(RelayFeatureIcon)), const Size(56, 56));
  });

  testWidgets('journey connects circles and preserves words at phone widths', (
    tester,
  ) async {
    usePhone(tester, size: const Size(320, 800));
    const labels = ['Sort memes', 'We look', 'You meet'];
    for (final scale in [1.0, 1.2999999, 1.3, 2.0]) {
      await tester.pumpWidget(
        harness(
          textScaler: TextScaler.linear(scale),
          const RelayJourney(
            steps: labels,
            step: 2,
            doneLabel: 'Done',
            nowLabel: 'Current',
            upcomingLabel: 'Upcoming',
          ),
        ),
      );
      for (final label in labels) {
        final richText = find.descendant(
          of: find.text(label),
          matching: find.byType(RichText),
        );
        final paragraph = tester.renderObject<RenderParagraph>(richText);
        var offset = 0;
        for (final word in label.split(' ')) {
          final boxes = paragraph.getBoxesForSelection(
            TextSelection(
              baseOffset: offset,
              extentOffset: offset + word.length,
            ),
          );
          expect(boxes.length, 1, reason: '$word at $scale');
          offset += word.length + 1;
        }
      }
      final first = tester.getTopLeft(find.text(labels.first));
      final second = tester.getTopLeft(find.text(labels[1]));
      expect(scale > 1 ? second.dy > first.dy : second.dy == first.dy, isTrue);
      final circles = find.descendant(
        of: find.byType(RelayJourney),
        matching: find.byWidgetPredicate(
          (widget) =>
              widget is Container &&
              widget.decoration is BoxDecoration &&
              (widget.decoration! as BoxDecoration).shape == BoxShape.circle,
        ),
      );
      expect(circles, findsNWidgets(3));
      final centers = [
        for (var i = 0; i < 3; i++) tester.getCenter(circles.at(i)),
      ];
      if (scale == 1.0) {
        final line = tester.getRect(find.byType(Divider));
        for (final center in centers) {
          expect(line.center.dy, closeTo(center.dy, 0.01));
        }
        expect(line.left, closeTo(centers.first.dx, 0.01));
        expect(line.right, closeTo(centers.last.dx, 0.01));
      } else {
        final pieces = find.byType(VerticalDivider);
        var end = centers.first.dy;
        for (var i = 0; i < pieces.evaluate().length; i++) {
          final piece = tester.getRect(pieces.at(i));
          expect(piece.center.dx, closeTo(centers.first.dx, 0.01));
          expect(piece.top, closeTo(end, 0.01), reason: 'gap at $scale');
          end = piece.bottom;
        }
        expect(end, closeTo(centers.last.dy, 0.01));
      }
      expect(tester.takeException(), isNull);
    }
    await tester.pumpWidget(
      harness(
        const Align(
          alignment: Alignment.centerLeft,
          child: SizedBox(
            width: 263,
            child: RelayJourney(
              steps: labels,
              step: 1,
              doneLabel: 'Done',
              nowLabel: 'Current',
              upcomingLabel: 'Upcoming',
            ),
          ),
        ),
      ),
    );
    expect(
      tester.getTopLeft(find.text(labels[1])).dy,
      greaterThan(tester.getTopLeft(find.text(labels.first)).dy),
    );
    expect(tester.takeException(), isNull);
  });

  testWidgets('step header exposes progress once and back remains usable', (
    tester,
  ) async {
    var backed = false;
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      harness(
        RelayStepHeader(
          title: 'Details',
          step: 2,
          stepCount: 4,
          onBack: () => backed = true,
        ),
      ),
    );
    expect(find.bySemanticsLabel('Step 2 of 4'), findsOneWidget);
    await tester.tap(find.byType(BackButton));
    expect(backed, isTrue);
    semantics.dispose();
  });
}

void _nothing() {}
