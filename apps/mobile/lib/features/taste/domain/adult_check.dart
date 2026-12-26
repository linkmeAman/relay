final RegExp _separated = RegExp(
  r'^\s*(\d{1,2})[\s./-]+(\d{1,2})[\s./-]+(\d{4})\s*$',
);
final RegExp _together = RegExp(r'^\s*(\d{2})(\d{2})(\d{4})\s*$');

/// Whether somebody born on the [typed] day, month and year is at least 18 on
/// [today]; null when it is no real past date. The date itself never leaves
/// this function (ADR-064).
bool? isAdult(String typed, DateTime today) {
  final match = _separated.firstMatch(typed) ?? _together.firstMatch(typed);
  if (match == null) return null;
  final day = int.parse(match[1]!);
  final month = int.parse(match[2]!);
  final year = int.parse(match[3]!);
  final born = DateTime.utc(year, month, day);
  final now = DateTime.utc(today.year, today.month, today.day);
  if (born.day != day || born.month != month) return null;
  if (year < 1900 || born.isAfter(now)) return null;
  // Somebody born on 29 February comes of age on 1 March.
  return !DateTime.utc(year + 18, month, day).isAfter(now);
}
