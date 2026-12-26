/// What the Memes area knows (ADR-064 to ADR-066). Pure Dart. The names on the
/// wire live in `crates/relay-protocol/src/taste.rs`, never here.
library;

enum TasteIntent { casualTalk, friendship, open }

enum HumourTag { dry, absurd, wholesome, dark, puns, sarcastic, niche }

/// [none] undoes an earlier answer.
enum TasteAnswer { like, pass, skip, none }

/// The optional tap after a like. Never used to choose people.
enum TasteTone { soMe, darkButFunny, sendingToFriend }

enum IntroductionReply { interested, notNow }

enum NoIntroduction {
  switchedOff,
  notEnoughAnswers,
  waiting,

  /// Something a newer server says. Shown as [waiting].
  unknown,
}

enum TasteReportReason { spam, harassment, underage, sexual, threat, other }

const int maxHumourTags = 3;
const int maxNicknameLength = 30;
const int maxCityLength = 60;

/// Likes and passes needed before anybody can be introduced.
const int neededAnswers = 20;

class TasteProfile {
  const TasteProfile({
    required this.nickname,
    required this.city,
    required this.language,
    required this.intent,
    required this.humourTags,
  });

  final String nickname;
  final String city;

  /// Two letters, such as `en`: the language of the memes.
  final String language;
  final TasteIntent intent;
  final List<HumourTag> humourTags;
}

class TasteMembership {
  const TasteMembership({
    required this.id,
    required this.profile,
    required this.introductions,
    required this.paused,
    required this.generation,
  });

  final String id;
  final TasteProfile profile;
  final bool introductions;
  final bool paused;

  /// A change names the generation it was made for, so that a late request
  /// never undoes a newer choice.
  final int generation;
}

/// What the person may do in the area now.
sealed class TasteAccess {
  const TasteAccess();
}

/// Switched off, an old server, or not on the list. [leaveId] is set when this
/// person still has taste data: then leaving stays possible, and reporting too
/// when [introductionId] names an open introduction. Nothing else (ADR-069).
final class TasteUnavailable extends TasteAccess {
  const TasteUnavailable({
    this.leaveId,
    this.introductionId,
    this.retry = false,
  });
  final String? leaveId;
  final String? introductionId;

  /// Set when the access could not be read: trying again can open the area.
  final bool retry;
}

/// The adult answer was "no". Only the person running the server can change it.
final class TasteRefused extends TasteAccess {
  const TasteRefused();
}

final class TasteNewcomer extends TasteAccess {
  const TasteNewcomer({this.newest});

  /// The newest closed membership; joining names it.
  final String? newest;
}

final class TasteMember extends TasteAccess {
  const TasteMember({
    required this.membership,
    required this.answered,
    this.introductionId,
  });
  final TasteMembership membership;
  final int answered;

  /// The open introduction, when the server named it with the access.
  final String? introductionId;
}

class TasteCard {
  const TasteCard({
    required this.id,
    required this.position,
    required this.description,
    required this.picture,
  });

  final String id;
  final int position;

  /// What the picture shows, for people who do not see it.
  final String description;

  /// The hash that names the picture.
  final String picture;
}

class TasteCardAnswer {
  const TasteCardAnswer({required this.cardId, required this.answer, this.tone})
    : assert(tone == null || answer == TasteAnswer.like);

  final String cardId;
  final TasteAnswer answer;
  final TasteTone? tone;
}

class TasteIntroduction {
  const TasteIntroduction({
    required this.id,
    required this.nickname,
    required this.shared,
    required this.closesAt,
    required this.reply,
    this.conversationId,
  });

  final String id;
  final String nickname;
  final List<TasteCard> shared;
  final DateTime closesAt;

  /// The person's own answer. The other one is never known.
  final IntroductionReply? reply;

  /// The ordinary chat, once both were interested.
  final String? conversationId;
}

typedef TasteIntroductionState = ({
  TasteIntroduction? introduction,
  NoIntroduction? reason,
});
