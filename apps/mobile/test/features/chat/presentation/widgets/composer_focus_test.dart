import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/presentation/widgets/composer.dart';

import '../../../../support/chat_fakes.dart';
import '../../../../support/pump.dart';

void main() {
  testWidgets('composer keeps focus when text crosses the byte limit', (
    tester,
  ) async {
    final phone = FakeChatRepository();
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(body: Composer(conversationId: 'c-1')),
        overrides: [chatRepositoryProvider.overrideWithValue(phone)],
      ),
    );
    await tester.pumpAndSettle();
    final field = find.byType(TextField);
    await tester.showKeyboard(field);
    final editable = tester.state<EditableTextState>(find.byType(EditableText));
    final within = List.filled(8192, 'a').join();
    for (final text in [within, '${within}a', within]) {
      tester.testTextInput.updateEditingValue(
        TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
          composing: TextRange(start: text.length - 1, end: text.length),
        ),
      );
      await tester.pump();
      expect(
        find.text('That message is too long.'),
        text.length > 8192 ? findsOneWidget : findsNothing,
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
      final value = tester.widget<TextField>(field).controller!.value;
      expect(value.selection, TextSelection.collapsed(offset: text.length));
      expect(
        value.composing,
        TextRange(start: text.length - 1, end: text.length),
      );
    }
  });
}
