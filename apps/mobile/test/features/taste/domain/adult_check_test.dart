import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/taste/domain/adult_check.dart';

void main() {
  final today = DateTime(2026, 12, 26, 23, 59);

  test('18 today is an adult, 18 tomorrow is not', () {
    expect(isAdult('26 12 2008', today), isTrue);
    expect(isAdult('27 12 2008', today), isFalse);
    expect(isAdult('27 12 2008', DateTime(2026, 12, 27)), isTrue);
  });

  test('somebody born on 29 February comes of age on 1 March', () {
    expect(isAdult('29 02 2008', DateTime(2026, 2, 28, 23)), isFalse);
    expect(isAdult('29 02 2008', DateTime(2026, 3, 1)), isTrue);
  });

  test('takes the ways people write a date', () {
    for (final text in [
      '24 03 1990',
      '24/3/1990',
      '24.03.1990',
      '24-03-1990',
      ' 24. 3. 1990 ',
      '24031990',
    ]) {
      expect(isAdult(text, today), isTrue, reason: text);
    }
  });

  test('anything else is no date, neither a yes nor a no', () {
    for (final text in [
      '',
      'yes',
      '31 02 1990',
      '29 02 2007',
      '00 01 1990',
      '01 13 1990',
      '24 03 90',
      '1990 03 24',
      '24 03 1899',
      '27 12 2026',
      '24 03 1990 1',
      '99999999999999999999 1 1990',
    ]) {
      expect(isAdult(text, today), isNull, reason: text);
    }
  });

  test('born today is a date and a no', () {
    expect(isAdult('26 12 2026', today), isFalse);
  });
}
