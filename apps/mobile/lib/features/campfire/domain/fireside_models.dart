import 'package:flutter/foundation.dart';

/// One of the two choices of a fireside question.
enum FiresidePick { first, second }

/// What became of sending a fireside answer.
enum FiresideAnswerResult { sent, alreadyAnswered, cannotShare }

/// The two choices of one day's fireside question.
@immutable
class FiresideQuestion {
  const FiresideQuestion({required this.first, required this.second});

  final String first;
  final String second;

  /// Raw choice text for [pick].
  String word(FiresidePick pick) => switch (pick) {
    FiresidePick.first => first,
    FiresidePick.second => second,
  };

  @override
  bool operator ==(Object other) =>
      other is FiresideQuestion &&
      other.first == first &&
      other.second == second;

  @override
  int get hashCode => Object.hash(first, second);
}

/// The first fireside answer of each person in a chat for one day.
@immutable
class FiresideAnswers {
  const FiresideAnswers({this.mine, this.theirs});

  final FiresidePick? mine;
  final FiresidePick? theirs;

  @override
  bool operator ==(Object other) =>
      other is FiresideAnswers && other.mine == mine && other.theirs == theirs;

  @override
  int get hashCode => Object.hash(mine, theirs);
}

final RegExp _dayPattern = RegExp(r'^(\d{4})-(\d{2})-(\d{2})$');

/// Parses a `YYYY-MM-DD` fireside day into a local calendar date, or null.
DateTime? firesideParseDay(String day) {
  final match = _dayPattern.firstMatch(day);
  if (match == null) return null;
  final year = int.parse(match[1]!);
  final month = int.parse(match[2]!);
  final dateDay = int.parse(match[3]!);
  final date = DateTime(year, month, dateDay);
  return date.year == year && date.month == month && date.day == dateDay
      ? date
      : null;
}

/// Capitalizes the first character of [word] for button labels and questions.
String firesideCapitalize(String word) {
  if (word.isEmpty) return word;
  return '${word[0].toUpperCase()}${word.substring(1)}';
}
