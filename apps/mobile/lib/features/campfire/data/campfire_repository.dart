import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/campfire_game.dart';

/// Campfire as the app sees it. Puzzles, rules and hints are the engine's, and
/// games stay on this phone.
///
/// Every call throws `RelayFailure`.
abstract class CampfireRepository {
  /// The puzzle with what was done before. An unknown ID is a failure.
  Future<CampfireGame> open(String puzzleId);

  /// Keeps the board and tells which fires are wrong and whether it is solved.
  /// A solved game never changes any more and comes back as it is.
  Future<CampfireGame> save(
    String puzzleId,
    List<FireCell> cells,
    Duration active,
  );

  /// Places the next fire or takes a wrong one away on the board last saved,
  /// and counts it.
  Future<CampfireGame> hint(String puzzleId, Duration active);

  /// The days from [from] to [to], both included, whose puzzle is solved.
  Future<List<DateTime>> solvedDays(DateTime from, DateTime to);

  /// The message that shares a solved puzzle in a chat.
  Future<String> shareText(String puzzleId);

  /// The ID of the puzzle for the local calendar day of [day].
  String dailyId(DateTime day);
}

final campfireRepositoryProvider = Provider<CampfireRepository>(
  (ref) => throw StateError('CampfireRepository is provided by bootstrap'),
);
