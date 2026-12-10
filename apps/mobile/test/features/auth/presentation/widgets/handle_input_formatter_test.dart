import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/auth/application/auth_field_rules.dart';
import 'package:relay/features/auth/presentation/widgets/handle_input_formatter.dart';

TextEditingValue _value(String text, {int? start, int? end}) {
  return TextEditingValue(
    text: text,
    selection: TextSelection(
      baseOffset: start ?? text.length,
      extentOffset: end ?? start ?? text.length,
    ),
  );
}

void main() {
  const formatter = HandleInputFormatter();

  test('filtering a character before the caret keeps the caret in place', () {
    // Regression (cubic P2, handle_input_formatter.dart:25): inserting "!"
    // in the middle used to move the caret to the end of the text.
    final result = formatter.formatEditUpdate(
      _value('alce', start: 2),
      _value('al!ce', start: 3),
    );

    expect(result.text, 'alce');
    expect(result.selection, const TextSelection.collapsed(offset: 2));
  });

  test('a pasted handle keeps the caret after the kept characters', () {
    final result = formatter.formatEditUpdate(_value(''), _value('@Alice!'));

    expect(result.text, 'alice');
    expect(result.selection, const TextSelection.collapsed(offset: 5));
  });

  test('an edited range maps both ends through filtering', () {
    final result = formatter.formatEditUpdate(
      _value('alice'),
      _value('a!lice', start: 1, end: 4),
    );

    expect(result.text, 'alice');
    expect(result.selection.baseOffset, 1);
    expect(result.selection.extentOffset, 3);
  });

  test('the caret is clamped when the text is truncated to the maximum', () {
    final long = 'a' * (AuthFieldRules.handleMaxLength + 5);
    final result = formatter.formatEditUpdate(_value(''), _value(long));

    expect(result.text.length, AuthFieldRules.handleMaxLength);
    expect(
      result.selection,
      TextSelection.collapsed(offset: AuthFieldRules.handleMaxLength),
    );
  });

  test('already-clean input is returned unchanged', () {
    final input = _value('alice_01', start: 3);
    expect(formatter.formatEditUpdate(_value('alice'), input), same(input));
  });

  test('normalizing capitals preserves selection direction and affinity', () {
    final result = formatter.formatEditUpdate(
      _value('alice'),
      const TextEditingValue(
        text: 'AL!ICE',
        selection: TextSelection(
          baseOffset: 5,
          extentOffset: 1,
          affinity: TextAffinity.upstream,
          isDirectional: true,
        ),
      ),
    );
    expect(result.text, 'alice');
    expect(
      result.selection,
      const TextSelection(
        baseOffset: 4,
        extentOffset: 1,
        affinity: TextAffinity.upstream,
        isDirectional: true,
      ),
    );
  });

  test('normalization preserves an absent selection', () {
    final result = formatter.formatEditUpdate(
      _value(''),
      const TextEditingValue(text: '@Alice!'),
    );
    expect(result.text, 'alice');
    expect(result.selection, const TextSelection.collapsed(offset: -1));
  });

  test('truncation leaves a caret inside the kept text in place', () {
    final result = formatter.formatEditUpdate(
      _value(''),
      _value('A' * 40, start: 3),
    );
    expect(result.text, 'a' * AuthFieldRules.handleMaxLength);
    expect(result.selection, const TextSelection.collapsed(offset: 3));
  });
}
