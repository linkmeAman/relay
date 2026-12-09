import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_avatar_button.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_fab.dart';
import 'package:relay/core/ui/components/relay_icon_button.dart';
import 'package:relay/core/ui/tokens/relay_radius.dart';

import 'harness.dart';

/// The Material that paints a button's container and default text color.
Material _materialOf(WidgetTester tester, String label) {
  return tester.widget<Material>(
    find
        .descendant(
          of: find.widgetWithText(RelayButton, label),
          matching: find.byType(Material),
        )
        .first,
  );
}

void _expectColor(Color? actual, Color expected, {double? alpha}) {
  expect(actual, isNotNull);
  expect(actual!.r, closeTo(expected.r, 0.002));
  expect(actual.g, closeTo(expected.g, 0.002));
  expect(actual.b, closeTo(expected.b, 0.002));
  expect(actual.a, closeTo(alpha ?? expected.a, 0.01));
}

void main() {
  group('RelayButton', () {
    testWidgets('the five variants use their spec colors', (tester) async {
      await tester.pumpWidget(
        harness(
          const Column(
            children: [
              RelayButton(label: 'Primary', onPressed: noop),
              RelayButton(
                label: 'Tonal',
                variant: RelayButtonVariant.tonal,
                onPressed: noop,
              ),
              RelayButton(
                label: 'Outlined',
                variant: RelayButtonVariant.outlined,
                onPressed: noop,
              ),
              RelayButton(
                label: 'Text',
                variant: RelayButtonVariant.text,
                onPressed: noop,
              ),
              RelayButton(
                label: 'Destructive',
                variant: RelayButtonVariant.destructive,
                onPressed: noop,
              ),
            ],
          ),
        ),
      );
      final scheme = schemeOf(tester, find.byType(Column).first);

      final primary = _materialOf(tester, 'Primary');
      _expectColor(primary.color, scheme.primary);
      _expectColor(primary.textStyle?.color, scheme.onPrimary);

      final tonal = _materialOf(tester, 'Tonal');
      _expectColor(tonal.color, scheme.primaryContainer);
      _expectColor(tonal.textStyle?.color, scheme.onPrimaryContainer);

      final outlined = _materialOf(tester, 'Outlined');
      final side = (outlined.shape! as OutlinedBorder).side;
      _expectColor(side.color, scheme.outline);
      expect(side.width, 1);
      _expectColor(outlined.textStyle?.color, scheme.onSurface);

      final text = _materialOf(tester, 'Text');
      expect(text.color?.a ?? 0, 0, reason: 'text buttons have no container');
      _expectColor(text.textStyle?.color, scheme.primary);

      final destructive = _materialOf(tester, 'Destructive');
      _expectColor(destructive.color, scheme.error);
      _expectColor(destructive.textStyle?.color, scheme.onError);
    });

    testWidgets('the deprecated secondary variant draws as outlined', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          const RelayButton(
            label: 'Secondary',
            // ignore: deprecated_member_use_from_same_package, deprecated_member_use
            variant: RelayButtonVariant.secondary,
            onPressed: noop,
          ),
        ),
      );
      expect(find.byType(OutlinedButton), findsOneWidget);
    });

    testWidgets('every variant is a pill with xl horizontal padding', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              for (final variant in [
                RelayButtonVariant.primary,
                RelayButtonVariant.tonal,
                RelayButtonVariant.outlined,
                RelayButtonVariant.text,
                RelayButtonVariant.destructive,
              ])
                RelayButton(
                  label: 'Continue ${variant.name}',
                  variant: variant,
                  onPressed: noop,
                ),
            ],
          ),
        ),
      );
      for (final button in tester.widgetList<RelayButton>(
        find.byType(RelayButton),
      )) {
        final shape = _materialOf(tester, button.label).shape;
        final isPill =
            shape is StadiumBorder ||
            (shape is RoundedRectangleBorder &&
                shape.borderRadius == BorderRadius.circular(RelayRadius.pill));
        expect(isPill, isTrue, reason: '${button.label} is a pill');
        final buttonWidth = tester.getSize(find.byWidget(button)).width;
        final labelWidth = tester.getSize(find.text(button.label)).width;
        expect(buttonWidth - labelWidth, 48, reason: 'xl (24) on each side');
      }
    });

    testWidgets('regular is 48 dp tall and large 56 dp with 16 sp text', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          const Column(
            children: [
              RelayButton(label: 'Regular', onPressed: noop),
              RelayButton(
                label: 'Large',
                size: RelayButtonSize.large,
                onPressed: noop,
              ),
            ],
          ),
        ),
      );
      final regular = tester.getSize(
        find.widgetWithText(RelayButton, 'Regular'),
      );
      final large = tester.getSize(find.widgetWithText(RelayButton, 'Large'));
      expect(regular.height, 48);
      expect(regular.width, greaterThanOrEqualTo(48));
      expect(large.height, 56);
      expect(_materialOf(tester, 'Large').textStyle?.fontSize, 16);
    });

    testWidgets('a one-letter button still reaches 48 dp (UID-008)', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayButton(
              label: 'A',
              variant: RelayButtonVariant.text,
              onPressed: noop,
            ),
          ),
        ),
      );
      final size = tester.getSize(find.byType(RelayButton));
      expect(size.width, greaterThanOrEqualTo(48));
      expect(size.height, greaterThanOrEqualTo(48));
    });

    testWidgets('expand makes the button full width', (tester) async {
      await tester.pumpWidget(
        harness(
          const SizedBox(
            width: 320,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                RelayButton(label: 'Wide', expand: true, onPressed: noop),
                RelayButton(label: 'Narrow', onPressed: noop),
              ],
            ),
          ),
        ),
      );
      expect(
        tester.getSize(find.widgetWithText(RelayButton, 'Wide')).width,
        320,
      );
      expect(
        tester.getSize(find.widgetWithText(RelayButton, 'Narrow')).width,
        lessThan(320),
      );
    });

    testWidgets('an icon sits before the label', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayButton(
              label: 'Add',
              icon: Icons.add_rounded,
              onPressed: noop,
            ),
          ),
        ),
      );
      final icon = tester.getCenter(find.byIcon(Icons.add_rounded));
      final label = tester.getCenter(find.text('Add'));
      expect(icon.dx, lessThan(label.dx));
    });

    testWidgets('tapping an enabled button calls onPressed', (tester) async {
      var taps = 0;
      await tester.pumpWidget(
        harness(RelayButton(label: 'Go', onPressed: () => taps += 1)),
      );
      await tester.tap(find.text('Go'));
      expect(taps, 1);
    });

    group('loading', () {
      Widget button({required bool loading, required VoidCallback onPressed}) {
        return Center(
          child: RelayButton(
            label: 'Create account',
            icon: Icons.arrow_forward_rounded,
            loading: loading,
            onPressed: onPressed,
          ),
        );
      }

      testWidgets('shows an 18 dp spinner instead of the label and icon', (
        tester,
      ) async {
        await tester.pumpWidget(
          harness(button(loading: true, onPressed: noop)),
        );
        expect(find.text('Create account'), findsNothing);
        expect(find.byIcon(Icons.arrow_forward_rounded), findsNothing);
        expect(
          tester.getSize(find.byType(CircularProgressIndicator)),
          const Size.square(18),
        );
      });

      testWidgets('keeps the width it had before loading', (tester) async {
        await tester.pumpWidget(
          harness(button(loading: false, onPressed: noop)),
        );
        final before = tester.getSize(find.byType(RelayButton));
        await tester.pumpWidget(
          harness(button(loading: true, onPressed: noop)),
        );
        final during = tester.getSize(find.byType(RelayButton));
        expect(during, before);
      });

      testWidgets('ignores taps', (tester) async {
        var taps = 0;
        await tester.pumpWidget(
          harness(button(loading: true, onPressed: () => taps += 1)),
        );
        await tester.tap(find.byType(RelayButton), warnIfMissed: false);
        await tester.pump();
        expect(taps, 0);
      });

      testWidgets('keeps its label for screen readers and is a live region', (
        tester,
      ) async {
        final semantics = tester.ensureSemantics();
        await tester.pumpWidget(
          harness(button(loading: true, onPressed: noop)),
        );
        expect(
          tester.getSemantics(find.bySemanticsLabel('Create account')),
          isSemantics(
            label: 'Create account',
            isButton: true,
            isLiveRegion: true,
          ),
        );
        semantics.dispose();
      });
    });

    group('disabled', () {
      testWidgets('is a disabled button for screen readers', (tester) async {
        final semantics = tester.ensureSemantics();
        await tester.pumpWidget(
          harness(const Center(child: RelayButton(label: 'Send'))),
        );
        expect(
          tester.getSemantics(find.bySemanticsLabel('Send')),
          isSemantics(
            label: 'Send',
            isButton: true,
            hasEnabledState: true,
            isEnabled: false,
          ),
        );
        semantics.dispose();
      });

      testWidgets('a disabled primary keeps the M3 38% on-surface look', (
        tester,
      ) async {
        await tester.pumpWidget(
          harness(const Center(child: RelayButton(label: 'Send'))),
        );
        final scheme = schemeOf(tester, find.byType(RelayButton));
        final material = _materialOf(tester, 'Send');
        _expectColor(material.textStyle?.color, scheme.onSurface, alpha: 0.38);
        expect(
          material.color?.a ?? 0,
          greaterThan(0),
          reason: 'still visibly a button',
        );
      });
    });

    testWidgets('fits at 200% text scale on a small phone (UID-011)', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const Padding(
            padding: EdgeInsets.all(16),
            child: Column(
              children: [
                RelayButton(
                  label: 'Create a new account and continue',
                  expand: true,
                  onPressed: noop,
                ),
                RelayButton(
                  label: 'Sign in',
                  size: RelayButtonSize.large,
                  icon: Icons.login_rounded,
                  onPressed: noop,
                ),
                RelayButton(
                  label: 'Remove device',
                  variant: RelayButtonVariant.destructive,
                  onPressed: noop,
                ),
              ],
            ),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayFab', () {
    Widget fab({bool extended = true, VoidCallback onPressed = noop}) {
      return Center(
        child: RelayFab(
          label: 'New chat',
          icon: Icons.edit_rounded,
          extended: extended,
          onPressed: onPressed,
        ),
      );
    }

    testWidgets('extended shows the label, 56 dp tall, in ember', (
      tester,
    ) async {
      await tester.pumpWidget(harness(fab(), scroll: false));
      expect(find.text('New chat'), findsOneWidget);
      expect(find.byIcon(Icons.edit_rounded), findsOneWidget);
      final size = tester.getSize(find.byType(FloatingActionButton));
      expect(size.height, 56);
      expect(size.width, greaterThan(56));
      final fabWidget = tester.widget<FloatingActionButton>(
        find.byType(FloatingActionButton),
      );
      final theme = Theme.of(tester.element(find.byType(RelayFab)));
      expect(
        fabWidget.backgroundColor ??
            theme.floatingActionButtonTheme.backgroundColor,
        theme.colorScheme.primary,
      );
      expect(
        fabWidget.foregroundColor ??
            theme.floatingActionButtonTheme.foregroundColor,
        theme.colorScheme.onPrimary,
      );
    });

    testWidgets('collapsed is a 56 dp icon-only button', (tester) async {
      await tester.pumpWidget(harness(fab(extended: false), scroll: false));
      expect(find.text('New chat'), findsNothing);
      expect(
        tester.getSize(find.byType(FloatingActionButton)),
        const Size.square(56),
      );
    });

    testWidgets('the tooltip is always the label', (tester) async {
      final semantics = tester.ensureSemantics();
      for (final extended in [true, false]) {
        await tester.pumpWidget(
          harness(fab(extended: extended), scroll: false),
        );
        expect(find.byTooltip('New chat'), findsOneWidget);
        expect(
          tester.getSemantics(find.byType(FloatingActionButton)),
          isSemantics(tooltip: 'New chat', isButton: true),
        );
      }
      semantics.dispose();
    });

    testWidgets('tapping calls onPressed', (tester) async {
      var taps = 0;
      await tester.pumpWidget(
        harness(fab(onPressed: () => taps += 1), scroll: false),
      );
      await tester.tap(find.byType(FloatingActionButton));
      expect(taps, 1);
    });

    testWidgets('the label collapses over short', (tester) async {
      await tester.pumpWidget(harness(fab(), scroll: false));
      final wide = tester.getSize(find.byType(FloatingActionButton)).width;
      await tester.pumpWidget(harness(fab(extended: false), scroll: false));
      await tester.pump(const Duration(milliseconds: 50));
      final midway = tester.getSize(find.byType(FloatingActionButton)).width;
      expect(midway, lessThan(wide));
      expect(midway, greaterThan(56));
      await tester.pumpAndSettle();
      expect(tester.getSize(find.byType(FloatingActionButton)).width, 56);
    });

    testWidgets('collapses instantly under reduced motion (UID-012)', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(fab(), scroll: false, reduceMotion: true),
      );
      await tester.pumpWidget(
        harness(fab(extended: false), scroll: false, reduceMotion: true),
      );
      await tester.pump();
      expect(tester.getSize(find.byType(FloatingActionButton)).width, 56);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(fab(), scroll: false, textScaler: doubleText),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayIconButton', () {
    testWidgets('every style is exactly 48×48 dp (UID-008)', (tester) async {
      await tester.pumpWidget(
        harness(
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              for (final style in RelayIconButtonStyle.values)
                RelayIconButton(
                  icon: Icons.send_rounded,
                  tooltip: style.name,
                  style: style,
                  onPressed: noop,
                ),
            ],
          ),
        ),
      );
      for (final style in RelayIconButtonStyle.values) {
        expect(
          tester.getSize(
            find.ancestor(
              of: find.byTooltip(style.name),
              matching: find.byType(RelayIconButton),
            ),
          ),
          const Size.square(48),
        );
      }
    });

    testWidgets('the tooltip is what screen readers hear (UID-009)', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayIconButton(
              icon: Icons.send_rounded,
              tooltip: 'Send',
              style: RelayIconButtonStyle.filled,
              onPressed: noop,
            ),
          ),
        ),
      );
      expect(find.byTooltip('Send'), findsOneWidget);
      expect(
        tester.getSemantics(find.byType(IconButton)),
        isSemantics(
          tooltip: 'Send',
          isButton: true,
          isEnabled: true,
          hasTapAction: true,
        ),
      );
      semantics.dispose();
    });

    testWidgets('the filled style is primary on onPrimary', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayIconButton(
              icon: Icons.send_rounded,
              tooltip: 'Send',
              style: RelayIconButtonStyle.filled,
              onPressed: noop,
            ),
          ),
        ),
      );
      final scheme = schemeOf(tester, find.byType(RelayIconButton));
      final material = tester.widget<Material>(
        find
            .descendant(
              of: find.byType(IconButton),
              matching: find.byType(Material),
            )
            .first,
      );
      _expectColor(material.color, scheme.primary);
    });

    testWidgets('taps call onPressed; null disables it', (tester) async {
      var taps = 0;
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              RelayIconButton(
                icon: Icons.add_rounded,
                tooltip: 'Add',
                onPressed: () => taps += 1,
              ),
              const RelayIconButton(
                icon: Icons.remove_rounded,
                tooltip: 'Remove',
                onPressed: null,
              ),
            ],
          ),
        ),
      );
      await tester.tap(find.byTooltip('Add'));
      await tester.tap(find.byTooltip('Remove'), warnIfMissed: false);
      expect(taps, 1);
      final disabled = tester.widget<IconButton>(
        find.ancestor(
          of: find.byIcon(Icons.remove_rounded),
          matching: find.byType(IconButton),
        ),
      );
      expect(disabled.onPressed, isNull);
    });
  });

  group('RelayAvatarButton', () {
    testWidgets('a 40 dp avatar in a 48 dp target', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayAvatarButton(
              handle: 'asha',
              tooltip: 'You',
              onPressed: noop,
            ),
          ),
        ),
      );
      expect(
        tester.getSize(find.byType(RelayAvatarButton)),
        const Size.square(48),
      );
      expect(tester.getSize(find.byType(RelayAvatar)), const Size.square(40));
    });

    testWidgets('a null handle shows a neutral person glyph', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayAvatarButton(
              handle: null,
              tooltip: 'You',
              onPressed: noop,
            ),
          ),
        ),
      );
      expect(find.byType(RelayAvatar), findsNothing);
      expect(find.byIcon(Icons.person_rounded), findsOneWidget);
      expect(
        tester.getSize(find.byType(RelayAvatarButton)),
        const Size.square(48),
      );
    });

    testWidgets('the tooltip is its semantics label and tapping works', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      var taps = 0;
      await tester.pumpWidget(
        harness(
          Center(
            child: RelayAvatarButton(
              handle: 'asha',
              tooltip: 'You',
              onPressed: () => taps += 1,
            ),
          ),
        ),
      );
      expect(tooltipOf('You'), findsOneWidget);
      final node = tester.getSemantics(find.bySemanticsLabel('You'));
      expect(node, isSemantics(label: 'You', isButton: true));
      expect(node.getSemanticsData().hasAction(SemanticsAction.tap), isTrue);
      expect(find.bySemanticsLabel('@asha'), findsNothing);
      await tester.tap(find.byType(RelayAvatarButton));
      expect(taps, 1);
      semantics.dispose();
    });
  });
}
