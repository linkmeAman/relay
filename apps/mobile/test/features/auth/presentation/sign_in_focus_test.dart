import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/auth/data/auth_repository.dart';
import 'package:relay/features/auth/presentation/screens/sign_in_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/fakes.dart';
import '../../../support/pump.dart';

void main() {
  testWidgets('sign-in password keeps focus as its error clears', (
    tester,
  ) async {
    await tester.pumpWidget(
      relayTestApp(
        const SignInScreen(),
        overrides: [
          authRepositoryProvider.overrideWithValue(FakeAuthRepository()),
          sessionStoreProvider.overrideWithValue(FakeSessionStore()),
        ],
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(FilledButton, 'Sign in'));
    await tester.pumpAndSettle();
    expect(find.text('This is required.'), findsNWidgets(2));
    final field = find.widgetWithText(TextField, 'Password');
    await tester.showKeyboard(field);
    final input = find.descendant(
      of: field,
      matching: find.byType(EditableText),
    );
    final editable = tester.state<EditableTextState>(input);
    const value = TextEditingValue(
      text: 'x',
      selection: TextSelection.collapsed(offset: 1),
      composing: TextRange(start: 0, end: 1),
    );
    tester.testTextInput.updateEditingValue(value);
    await tester.pump();
    expect(find.text('This is required.'), findsOneWidget);
    expect(tester.state<EditableTextState>(input), same(editable));
    expect(tester.widget<EditableText>(input).focusNode.hasFocus, isTrue);
    expect(tester.testTextInput.isVisible, isTrue);
    expect(tester.widget<TextField>(field).controller!.value, value);
  });
}
