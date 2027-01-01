/// Which puzzle an ID means, for its title. The engine checks IDs strictly;
/// here an unknown one has no title and nothing else.
sealed class CampfirePuzzle {
  const CampfirePuzzle();

  static final RegExp _daily = RegExp(r'^d-(\d{4})-(\d{2})-(\d{2})$');
  static final RegExp _practice = RegExp(r'^p-([1-9]\d{0,7})-([678])$');

  static CampfirePuzzle? parse(String id) {
    if (_daily.firstMatch(id) case final match?) {
      final [year, month, day] = [
        for (var i = 1; i <= 3; i++) int.parse(match[i]!),
      ];
      final date = DateTime(year, month, day);
      // A day such as 31 February runs over into the next month.
      return year >= 2026 &&
              year <= 2199 &&
              date.month == month &&
              date.day == day
          ? DailyCampfire(date)
          : null;
    }
    if (_practice.firstMatch(id) case final match?) {
      return PracticeCampfire(int.parse(match[1]!), int.parse(match[2]!));
    }
    return null;
  }
}

class DailyCampfire extends CampfirePuzzle {
  const DailyCampfire(this.day);

  /// The start of the calendar day.
  final DateTime day;

  bool isOn(DateTime other) =>
      day.year == other.year &&
      day.month == other.month &&
      day.day == other.day;
}

class PracticeCampfire extends CampfirePuzzle {
  const PracticeCampfire(this.number, this.size);

  static const List<int> sizes = [6, 7, 8];
  static const int highest = 99999999;

  final int number;
  final int size;

  String get id => 'p-$number-$size';
}
