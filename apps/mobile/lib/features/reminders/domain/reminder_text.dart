import 'reminder_models.dart';

/// The longest reminder, in Unicode characters, as the engine counts them.
const int reminderTextLimit = 200;

final RegExp _gaps = RegExp(r'[\s\p{Cc}]+', unicode: true);

/// [text] on one line: every run of spaces, line breaks and control characters
/// becomes one space. The engine takes no control characters.
String cleanReminderText(String text) => text.replaceAll(_gaps, ' ').trim();

/// What is wrong with a [cleaned] text, or null.
ReminderProblem? reminderTextProblem(String cleaned) {
  if (cleaned.isEmpty) return ReminderProblem.textEmpty;
  if (cleaned.runes.length > reminderTextLimit) {
    return ReminderProblem.textTooLong;
  }
  return null;
}

/// The text of a reminder made from a chat message.
String reminderTextFromMessage(String message) =>
    cutAtWord(cleanReminderText(message), reminderTextLimit);

/// [text] with at most [limit] characters, ending at a whole word. A word that
/// would take more than half of the room, such as a long link, is cut itself.
String cutAtWord(String text, int limit) {
  final runes = text.runes.toList();
  if (runes.length <= limit) return text;
  final cut = String.fromCharCodes(runes.take(limit));
  if (runes[limit] == 0x20) return cut.trimRight();
  final space = cut.lastIndexOf(' ');
  if (space >= cut.length ~/ 2) return cut.substring(0, space).trimRight();
  // Not in the middle of a joined emoji or an accent.
  return cut.replaceFirst(RegExp(r'[\u200d\ufe0f\p{M}]+$', unicode: true), '');
}
