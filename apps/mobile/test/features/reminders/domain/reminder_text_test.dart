import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/reminders/domain/reminder_models.dart';
import 'package:relay/features/reminders/domain/reminder_text.dart';

void main() {
  test('a text is one line without control characters', () {
    expect(cleanReminderText('  Buy\n\tmilk\u0000 \r\n now '), 'Buy milk now');
    expect(cleanReminderText(' \n '), '');
  });

  test('the limit counts Unicode characters, as the engine does', () {
    expect(reminderTextProblem(''), ReminderProblem.textEmpty);
    expect(reminderTextProblem('\u{1F525}' * 200), isNull);
    expect(reminderTextProblem('\u{1F525}' * 201), ReminderProblem.textTooLong);
  });

  test('a message is cut to 200 characters at a word', () {
    expect(reminderTextFromMessage('Buy milk'), 'Buy milk');
    final long = List.filled(60, 'milk').join(' ');
    final cut = reminderTextFromMessage(long);
    // 40 words with their spaces are 199 characters.
    expect(cut, List.filled(40, 'milk').join(' '));
    expect(reminderTextProblem(cut), isNull);
  });

  test('a word that ends exactly at the limit stays whole', () {
    final word = 'a' * 100;
    expect(cutAtWord('$word ${'b' * 99} c', 200), '$word ${'b' * 99}');
  });

  test('a long link is cut itself instead of being dropped', () {
    final cut = reminderTextFromMessage('See https://x.example/${'a' * 300}');
    expect(cut, hasLength(200));
    expect(cut, startsWith('See https://x.example/aaa'));
  });

  test('a cut never ends inside a joined emoji or an accent', () {
    const family = '\u{1F468}\u200d\u{1F469}';
    expect(cutAtWord('$family$family', 5), '$family\u{1F468}');
    expect(cutAtWord('aae\u0301e', 4), 'aae');
  });
}
