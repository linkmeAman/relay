import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_meme_icon.dart';
import 'package:relay/core/ui/components/relay_nav_bar.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';
import 'package:relay/core/ui/tokens/relay_colors.dart';

import '../../../support/pump.dart';

void main() {
  Widget bar({
    int count = 0,
    bool dot = false,
    int selected = 0,
    ValueChanged<int>? onSelected,
  }) {
    return RelayNavBar(
      selectedIndex: selected,
      onSelected: onSelected ?? (_) {},
      items: [
        RelayNavItem(
          area: RelayColors.freshSemantic.areaChats,
          icon: const Icon(Icons.chat_bubble_outline_rounded),
          selectedIcon: const Icon(Icons.chat_bubble_rounded),
          label: 'Chats',
          semantics: 'Chats, tab 1 of 3',
          count: count,
          dot: dot,
        ),
        RelayNavItem(
          area: RelayColors.freshSemantic.areaMemes,
          icon: RelayMemeIcon(),
          selectedIcon: RelayMemeIcon(filled: true),
          label: 'Memes',
          semantics: 'Memes, tab 2 of 3',
        ),
        RelayNavItem(
          area: RelayColors.freshSemantic.areaYou,
          icon: Icon(Icons.person_outline_rounded),
          selectedIcon: Icon(Icons.person_rounded),
          label: 'You',
          semantics: 'You, tab 3 of 3',
        ),
      ],
    );
  }

  for (final size in [
    const Size(320, 568),
    const Size(360, 640),
    const Size(390, 844),
    const Size(900, 1000),
  ]) {
    for (final scale in [1.0, 1.3, 2.0]) {
      testWidgets('layout $size at $scale', (tester) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          relayTestApp(
            Scaffold(bottomNavigationBar: bar()),
            textScaler: TextScaler.linear(scale),
          ),
        );
        final material = tester.widget<Material>(
          find
              .descendant(
                of: find.byType(RelayNavBar),
                matching: find.byType(Material),
              )
              .first,
        );
        final docked = size.width < 340 || size.height < 640 || scale > 1.3;
        expect(
          (material.shape! as RoundedRectangleBorder).borderRadius,
          docked
              ? const BorderRadius.vertical(top: Radius.circular(24))
              : BorderRadius.circular(999),
        );
        expect(
          tester.getSize(find.byType(RelayNavBar)).height,
          greaterThanOrEqualTo(64),
        );
        for (final label in ['Chats', 'Memes', 'You']) {
          expect(find.text(label), findsOneWidget);
          expect(
            tester.getRect(find.text(label)).bottom,
            lessThanOrEqualTo(size.height),
          );
        }
        expect(tester.takeException(), isNull);
      });
    }
  }

  for (final scale in [1.0, 2.0]) {
    for (final direction in TextDirection.values) {
      for (final count in [3, 100]) {
        testWidgets('badge geometry $count at $scale in $direction', (
          tester,
        ) async {
          await tester.pumpWidget(
            relayTestApp(
              Directionality(
                textDirection: direction,
                child: Scaffold(bottomNavigationBar: bar(count: count)),
              ),
              textScaler: TextScaler.linear(scale),
            ),
          );
          final icon = tester.getRect(find.byIcon(Icons.chat_bubble_rounded));
          final badge = tester.getRect(find.text(count == 100 ? '99+' : '3'));
          final label = tester.getRect(find.text('Chats'));
          // The number sits on the icon's outer edge and grows outwards.
          final covered = direction == TextDirection.ltr
              ? icon.right - badge.left
              : badge.right - icon.left;
          expect(covered, lessThanOrEqualTo(4));
          expect(badge.overlaps(label), isFalse);
          expect(badge.bottom, lessThan(label.top));
          expect(icon.center.dx, moreOrLessEquals(label.center.dx, epsilon: 1));
          expect(tester.takeException(), isNull);
        });
      }
    }
  }

  for (final count in [0, 5, 100]) {
    testWidgets('badge $count', (tester) async {
      await tester.pumpWidget(
        relayTestApp(Scaffold(bottomNavigationBar: bar(count: count))),
      );
      if (count == 0) {
        expect(find.text('0'), findsNothing);
      } else {
        expect(find.text(count > 99 ? '99+' : '$count'), findsOneWidget);
      }
    });
  }

  for (final theme in [
    AppTheme.forLook(RelayLook.fresh),
    AppTheme.forLook(RelayLook.pop),
  ]) {
    testWidgets('nothing of the page shows through or below the floating bar, '
        '${theme.brightness}', (tester) async {
      tester.view.physicalSize = const Size(420, 933);
      tester.view.devicePixelRatio = 1;
      tester.view.padding = const FakeViewPadding(bottom: 15);
      addTearDown(tester.view.reset);
      final key = GlobalKey();
      Future<ByteData> pixels(Color page) async {
        await tester.pumpWidget(
          MaterialApp(
            theme: theme,
            home: RepaintBoundary(
              key: key,
              child: Scaffold(
                extendBody: true,
                body: ColoredBox(color: page, child: const SizedBox.expand()),
                bottomNavigationBar: bar(),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        final boundary =
            key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
        return (await tester.runAsync(() async {
          final image = await boundary.toImage();
          return (await image.toByteData())!;
        }))!;
      }

      final red = await pixels(const Color(0xFFFF0000));
      final blue = await pixels(const Color(0xFF0000FF));
      final rect = tester.getRect(find.byType(RelayNavBar));
      int at(ByteData image, double x, double y) =>
          image.getUint32((y.floor() * 420 + x.floor()) * 4);
      // Every point of the lower part, and the whole bar without its round ends.
      final pill = tester.getRect(
        find
            .descendant(
              of: find.byType(RelayNavBar),
              matching: find.byType(Material),
            )
            .first,
      );
      final ends = pill.height / 2;
      for (var y = rect.top.ceil(); y < 933; y++) {
        for (var x = 0; x < 420; x++) {
          final inPill =
              x > pill.left + ends &&
              x < pill.right - ends &&
              y > pill.top + 1 &&
              y < pill.bottom - 1;
          final onGround = y > rect.top + rect.height * .4 + 1;
          if (!inPill && !onGround) continue;
          final point = Offset(x.toDouble(), y.toDouble());
          if (at(red, point.dx, point.dy) != at(blue, point.dx, point.dy)) {
            fail('the page shows at $point');
          }
        }
      }
      // Above the bar the page is there as before.
      expect(at(red, 210, rect.top - 4), isNot(at(blue, 210, rect.top - 4)));
    });
  }

  testWidgets('beside the floating bar the page still takes taps', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(420, 933);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    var taps = 0;
    var selected = -1;
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(
          extendBody: true,
          body: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: () => taps += 1,
          ),
          bottomNavigationBar: bar(onSelected: (index) => selected = index),
        ),
      ),
    );
    final rect = tester.getRect(find.byType(RelayNavBar));
    await tester.tapAt(Offset(rect.left + 4, rect.center.dy));
    expect(taps, 1);
    await tester.tap(find.text('Memes'));
    expect((taps, selected), (1, 1));
  });

  testWidgets('badges use unread colors and a bar-colored border', (
    tester,
  ) async {
    for (final count in [0, 100]) {
      await tester.pumpWidget(
        relayTestApp(
          Scaffold(bottomNavigationBar: bar(count: count, dot: true)),
        ),
      );
      final context = tester.element(find.byType(RelayNavBar));
      final colors = RelaySemanticColors.of(context);
      final containers = tester.widgetList<Container>(
        find.descendant(
          of: find.byType(RelayNavBar),
          matching: find.byType(Container),
        ),
      );
      final badge = containers.singleWhere(
        (container) =>
            container.decoration is BoxDecoration &&
            (container.decoration! as BoxDecoration).color ==
                colors.unreadBadge,
      );
      final decoration = badge.decoration! as BoxDecoration;
      expect(
        decoration.border,
        Border.all(
          color: Theme.of(context).colorScheme.surfaceContainerLow,
          width: 2,
        ),
      );
      if (count > 0) {
        expect(
          tester.widget<Text>(find.text('99+')).style?.color,
          colors.onUnreadBadge,
        );
      }
    }
  });

  testWidgets('badge does not move the icon or add semantics at 200% text', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    Future<Offset> iconPosition(int count) async {
      await tester.pumpWidget(
        relayTestApp(
          Scaffold(bottomNavigationBar: bar(count: count)),
          textScaler: const TextScaler.linear(2),
        ),
      );
      return tester.getTopLeft(find.byIcon(Icons.chat_bubble_rounded));
    }

    final withoutBadge = await iconPosition(0);
    expect(await iconPosition(100), withoutBadge);
    expect(find.text('99+'), findsOneWidget);
    expect(find.bySemanticsLabel('Chats, tab 1 of 3'), findsOneWidget);
    expect(find.bySemanticsLabel('99+'), findsNothing);
    expect(tester.takeException(), isNull);
    semantics.dispose();
  });

  for (final theme in [
    AppTheme.forLook(RelayLook.fresh),
    AppTheme.forLook(RelayLook.pop),
  ]) {
    test('new colour pairs meet contrast in ${theme.brightness}', () {
      final c = theme.colorScheme;
      double contrast(Color a, Color b) {
        final l1 = a.computeLuminance();
        final l2 = b.computeLuminance();
        return (l1 > l2 ? l1 + .05 : l2 + .05) /
            (l1 > l2 ? l2 + .05 : l1 + .05);
      }

      expect(
        contrast(c.onPrimaryContainer, c.primaryContainer),
        greaterThanOrEqualTo(4.5),
      );
      expect(
        contrast(c.onSurfaceVariant, c.surfaceContainerLowest),
        greaterThanOrEqualTo(4.5),
      );
      expect(contrast(c.primary, c.primaryContainer), greaterThanOrEqualTo(3));
      expect(contrast(c.onPrimary, c.primary), greaterThanOrEqualTo(4.5));
      expect(contrast(c.onSecondary, c.secondary), greaterThanOrEqualTo(4.5));
      expect(contrast(c.onError, c.error), greaterThanOrEqualTo(4.5));
    });
  }

  testWidgets('tap and semantics select tabs', (tester) async {
    var selected = 0;
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      relayTestApp(
        Scaffold(bottomNavigationBar: bar(onSelected: (i) => selected = i)),
      ),
    );
    await tester.tap(find.text('Memes'));
    expect(selected, 1);
    final node = tester.getSemantics(find.bySemanticsLabel('You, tab 3 of 3'));
    expect(node.getSemanticsData().role, SemanticsRole.tab);
    node.owner!.performAction(node.id, SemanticsAction.tap);
    expect(selected, 2);
    semantics.dispose();
  });

  testWidgets('reduced motion moves the selection immediately', (tester) async {
    Widget screen(int selected) => relayTestApp(
      MediaQuery(
        data: const MediaQueryData(disableAnimations: true),
        child: Scaffold(bottomNavigationBar: bar(selected: selected)),
      ),
    );
    await tester.pumpWidget(screen(0));
    await tester.pumpWidget(screen(2));
    final animation = tester.widget<AnimatedAlign>(find.byType(AnimatedAlign));
    expect(animation.duration, Duration.zero);
  });
}
