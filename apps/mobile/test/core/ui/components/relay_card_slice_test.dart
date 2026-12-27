import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_card_slice.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';

import 'harness.dart';

/// The one card around chats and blocked people, drawn row by row (UID-040).
void main() {
  for (final length in [1, 2, 3]) {
    testWidgets('$length rows make one card', (tester) async {
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              for (var i = 0; i < length; i++)
                RelayCardSlice(
                  key: ValueKey(i),
                  index: i,
                  length: length,
                  child: SizedBox(height: 56, child: Text('row $i')),
                ),
            ],
          ),
        ),
      );
      final scheme = schemeOf(tester, find.text('row 0'));
      final edge = BorderSide(
        color: RelaySemanticColors.of(tester.element(find.text('row 0')))
            .cardBorder,
      );
      const round = Radius.circular(24);
      for (var i = 0; i < length; i++) {
        final slice = find.byKey(ValueKey(i));
        Finder inside(Type type) =>
            find.descendant(of: slice, matching: find.byType(type));
        final first = i == 0;
        final last = i == length - 1;
        final corners = BorderRadius.vertical(
          top: first ? round : Radius.zero,
          bottom: last ? round : Radius.zero,
        );
        expect(
          tester.widget<DecoratedBox>(inside(DecoratedBox).first).decoration,
          BoxDecoration(
            borderRadius: corners,
            border: Border(
              left: edge,
              right: edge,
              top: first ? edge : BorderSide.none,
              bottom: last ? edge : BorderSide.none,
            ),
          ),
        );
        final surface = tester.widget<Material>(inside(Material));
        expect(surface.color, scheme.surfaceContainerLow);
        expect(surface.borderRadius, corners);
        expect(inside(Divider), first ? findsNothing : findsOneWidget);
        if (!first) {
          expect(
            tester.getRect(slice).top,
            tester.getRect(find.byKey(ValueKey(i - 1))).bottom,
            reason: 'no gap between the rows',
          );
        }
      }
      expect(tester.takeException(), isNull);
    });
  }
}
