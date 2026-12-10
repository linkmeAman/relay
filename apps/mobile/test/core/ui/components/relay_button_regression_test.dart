import 'dart:ui' show Tristate;

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/ui/components/relay_button.dart';

import 'harness.dart';

void main() {
  testWidgets(
    'loading announces localized progress while retaining action label',
    (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(const RelayButton(label: 'Continue', loading: true)),
      );
      final node = tester.getSemantics(find.bySemanticsLabel('Continue'));
      expect(node.value, 'In progress');
      expect(node.flagsCollection.isLiveRegion, isTrue);
      expect(node.flagsCollection.isEnabled, Tristate.isFalse);
      semantics.dispose();
    },
  );
}
