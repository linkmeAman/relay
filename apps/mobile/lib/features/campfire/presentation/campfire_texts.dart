import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/app_localizations.dart';
import '../domain/campfire_puzzle.dart';

/// `3:42`, and `1:03:42` from one hour on.
String campfireTime(int seconds) {
  String two(int value) => value.toString().padLeft(2, '0');
  final minutes = seconds ~/ 60;
  final rest = two(seconds % 60);
  return minutes < 60
      ? '$minutes:$rest'
      : '${minutes ~/ 60}:${two(minutes % 60)}:$rest';
}

/// The same time in words: a screen reader takes `3:42` for a time of day.
String campfireTimeSpoken(AppLocalizations l10n, int seconds) =>
    l10n.campfireTimeSpoken(seconds ~/ 60, seconds % 60);

/// The date of a daily puzzle, or "Today's puzzle" when it is the one of
/// [today]; "Practice" for the others. Null for an ID nobody knows.
String? campfirePuzzleName(
  BuildContext context,
  String puzzleId, {
  DateTime? today,
}) {
  final l10n = AppLocalizations.of(context);
  return switch (CampfirePuzzle.parse(puzzleId)) {
    final DailyCampfire daily when today != null && daily.isOn(today) =>
      l10n.campfireToday,
    DailyCampfire(:final day) => DateFormat.MMMMd(
      Localizations.localeOf(context).toLanguageTag(),
    ).format(day),
    PracticeCampfire() => l10n.campfirePractice,
    null => null,
  };
}
