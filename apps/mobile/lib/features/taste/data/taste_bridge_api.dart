import '../../../bridge/generated/api/taste.dart' as bridge_taste;

/// Seam over the generated Memes calls, so the repository can be tested without
/// `RustLib` (UIA-015, UIA-018).
abstract class TasteBridgeApi {
  Future<bridge_taste.TasteAccessRow> access();

  Future<bridge_taste.TasteAccessRow> join({
    required String? after,
    required bool adult,
    required String consentVersion,
    required bool introductions,
    required bridge_taste.TasteProfileRow? profile,
  });

  Future<bridge_taste.TasteMembershipRow> updateProfile({
    required String membershipId,
    required int generation,
    required bridge_taste.TasteProfileRow profile,
  });

  Future<bridge_taste.TasteMembershipRow> setPaused({
    required String membershipId,
    required int generation,
    required bool paused,
  });

  Future<bridge_taste.TasteMembershipRow> setIntroductions({
    required String membershipId,
    required int generation,
    required bool introductions,
  });

  Future<void> leave(String membershipId);

  Future<List<bridge_taste.TasteCardRow>> deck(String membershipId);

  Future<List<int>> picture(String hash);

  Future<List<bridge_taste.TasteAnswerRow>> answers(String membershipId);

  Future<void> answer(String membershipId, bridge_taste.TasteAnswerRow answer);

  Stream<bool> unsent();

  Future<void> flush();

  Future<bridge_taste.TasteIntroductionAnswer> introduction();

  Future<String?> reply(String introductionId, String reply);

  Future<void> report(String introductionId, String reason);
}

/// Default [TasteBridgeApi] over the generated `flutter_rust_bridge` functions.
class FrbTasteBridgeApi implements TasteBridgeApi {
  const FrbTasteBridgeApi();

  @override
  Future<bridge_taste.TasteAccessRow> access() => bridge_taste.tasteAccess();

  @override
  Future<bridge_taste.TasteAccessRow> join({
    required String? after,
    required bool adult,
    required String consentVersion,
    required bool introductions,
    required bridge_taste.TasteProfileRow? profile,
  }) => bridge_taste.tasteJoin(
    after: after,
    adult: adult,
    consentVersion: consentVersion,
    introductions: introductions,
    entered: profile,
  );

  @override
  Future<bridge_taste.TasteMembershipRow> updateProfile({
    required String membershipId,
    required int generation,
    required bridge_taste.TasteProfileRow profile,
  }) => bridge_taste.tasteUpdateProfile(
    membershipId: membershipId,
    generation: generation,
    entered: profile,
  );

  @override
  Future<bridge_taste.TasteMembershipRow> setPaused({
    required String membershipId,
    required int generation,
    required bool paused,
  }) => bridge_taste.tasteSetPaused(
    membershipId: membershipId,
    generation: generation,
    paused: paused,
  );

  @override
  Future<bridge_taste.TasteMembershipRow> setIntroductions({
    required String membershipId,
    required int generation,
    required bool introductions,
  }) => bridge_taste.tasteSetIntroductions(
    membershipId: membershipId,
    generation: generation,
    introductions: introductions,
  );

  @override
  Future<void> leave(String membershipId) =>
      bridge_taste.tasteLeave(membershipId: membershipId);

  @override
  Future<List<bridge_taste.TasteCardRow>> deck(String membershipId) =>
      bridge_taste.tasteDeck(membershipId: membershipId);

  @override
  Future<List<int>> picture(String hash) =>
      bridge_taste.tastePicture(hash: hash);

  @override
  Future<List<bridge_taste.TasteAnswerRow>> answers(String membershipId) =>
      bridge_taste.tasteAnswers(membershipId: membershipId);

  @override
  Future<void> answer(
    String membershipId,
    bridge_taste.TasteAnswerRow answer,
  ) => bridge_taste.tasteAnswer(membershipId: membershipId, entered: answer);

  @override
  Stream<bool> unsent() => bridge_taste.tasteUnsentStream();

  @override
  Future<void> flush() => bridge_taste.tasteFlush();

  @override
  Future<bridge_taste.TasteIntroductionAnswer> introduction() =>
      bridge_taste.tasteIntroduction();

  @override
  Future<String?> reply(String introductionId, String reply) =>
      bridge_taste.tasteReply(introductionId: introductionId, reply: reply);

  @override
  Future<void> report(String introductionId, String reason) =>
      bridge_taste.tasteReport(introductionId: introductionId, reason: reason);
}
