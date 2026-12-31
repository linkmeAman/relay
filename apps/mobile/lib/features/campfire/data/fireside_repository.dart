import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/fireside_models.dart';

/// Fireside questions and answers as the app sees them. Pairs and message
/// matching live in the engine (UIA-017).
///
/// Every call throws `RelayFailure`.
abstract class FiresideRepository {
  /// The two choices of [day]'s fireside question (`YYYY-MM-DD`).
  FiresideQuestion question(String day);

  /// Sends this user's answer to [day]'s question in [conversationId].
  Future<FiresideAnswerResult> answer(
    String conversationId,
    String day,
    FiresidePick choice,
  );

  /// The first answer of each person in [conversationId] for [day].
  Future<FiresideAnswers> answers(String conversationId, String day);

  /// Watches answers in [conversationId] for [day], refreshing when messages
  /// or pending sends change.
  Stream<FiresideAnswers> watchAnswers(String conversationId, String day);

  /// The `YYYY-MM-DD` identifier for the local calendar day of [day].
  String dayId(DateTime day);
}

final firesideRepositoryProvider = Provider<FiresideRepository>(
  (ref) => throw StateError('FiresideRepository is provided by bootstrap'),
);
