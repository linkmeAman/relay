//! Wire types of the Memes area (`ADR-064`, `ADR-065`, `ADR-066`).
//!
//! Names, places, answers and people never appear in `Debug` output (`SEC-001`).

use std::fmt;

use relay_domain::ConversationId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Paths under `/v1/matching`. The status path is [`super::http::paths::MATCHING_STATUS`].
pub mod paths {
    use uuid::Uuid;

    /// `GET` reads the caller's membership, `POST` joins.
    pub const MEMBERSHIP: &str = "/v1/matching/membership";
    /// `DELETE` leaves one membership period.
    pub const MEMBERSHIP_BY_ID: &str = "/v1/matching/membership/{id}";
    /// `PUT` replaces the profile.
    pub const PROFILE: &str = "/v1/matching/membership/{id}/profile";
    /// `PUT` pauses or resumes.
    pub const PAUSED: &str = "/v1/matching/membership/{id}/paused";
    /// `PUT` switches introductions on or off.
    pub const INTRODUCTIONS: &str = "/v1/matching/membership/{id}/introductions";
    /// `GET` reads one page of the common deck.
    pub const CARDS: &str = "/v1/matching/membership/{id}/cards";
    /// `GET` reads the caller's own answers, `PUT` saves a batch.
    pub const ANSWERS: &str = "/v1/matching/membership/{id}/answers";
    /// `GET` reads the bytes of one card picture by its SHA-256.
    pub const PICTURE: &str = "/v1/matching/pictures/{hash}";
    /// `GET` reads the caller's open introduction.
    pub const INTRODUCTION: &str = "/v1/matching/introduction";
    /// `PUT` answers an introduction.
    pub const REPLY: &str = "/v1/matching/introductions/{id}/reply";
    /// `POST` reports an introduction.
    pub const REPORT: &str = "/v1/matching/introductions/{id}/report";

    /// Fills the one placeholder of `path` with an ID.
    pub fn with_id(path: &str, id: Uuid) -> String {
        path.replace("{id}", &id.to_string())
    }

    /// Fills the placeholder of [`PICTURE`] with a lowercase hexadecimal hash.
    pub fn picture(hash: &str) -> String {
        PICTURE.replace("{hash}", hash)
    }
}

/// Most answers in one `PUT` and most cards or answers in one page.
pub const MAX_ITEMS: usize = 50;
/// Most humour tags of one person.
pub const MAX_HUMOUR_TAGS: usize = 3;
/// Answers a person needs before a round considers them.
pub const NEEDED_ANSWERS: u32 = 20;

macro_rules! wire_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$variant_doc:meta])* $variant:ident = $wire:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$variant_doc])* $variant,)+
            /// A value this version does not know. Servers refuse it, clients show a neutral state.
            #[serde(other)]
            Unknown,
        }

        impl $name {
            /// The stable wire string.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                    Self::Unknown => "unknown",
                }
            }

            /// Parses a known wire string.
            pub fn from_wire(value: &str) -> Option<Self> {
                match value {
                    $($wire => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "([REDACTED])"))
            }
        }
    };
}

wire_enum!(
    /// What somebody hopes to find.
    Intent {
        /// Casual talk.
        CasualTalk = "casual_talk",
        /// Friendship.
        Friendship = "friendship",
        /// Open to anything.
        Open = "open",
    }
);
wire_enum!(
    /// A kind of humour somebody names for themselves.
    HumourTag {
        /// Dry humour.
        Dry = "dry",
        /// Absurd humour.
        Absurd = "absurd",
        /// Wholesome humour.
        Wholesome = "wholesome",
        /// Dark humour.
        Dark = "dark",
        /// Puns.
        Puns = "puns",
        /// Sarcasm.
        Sarcastic = "sarcastic",
        /// Niche humour.
        Niche = "niche",
    }
);
wire_enum!(
    /// The answer to one card. `none` undoes an earlier answer.
    CardAnswer {
        /// Liked.
        Like = "like",
        /// Not liked.
        Pass = "pass",
        /// Skipped; counts as no answer.
        Skip = "skip",
        /// Undone.
        None = "none",
    }
);
wire_enum!(
    /// The optional tap after a like. Never used for scoring (`ADR-064`).
    Tone {
        /// "So me".
        SoMe = "so_me",
        /// "Dark but funny".
        DarkButFunny = "dark_but_funny",
        /// "Sending to a friend".
        SendingToFriend = "sending_to_friend",
    }
);
wire_enum!(
    /// What happened to one uploaded answer.
    AnswerStatus {
        /// Stored.
        Saved = "saved",
        /// This device already sent this or a newer revision.
        Unchanged = "unchanged",
        /// The card is no longer in the deck.
        Gone = "gone",
    }
);
wire_enum!(
    /// What happened to a request to join.
    JoinOutcome {
        /// There is an open membership now, new or from before.
        Joined = "joined",
        /// The adult answer is, or was before, "no". Only the operator can change it.
        Refused = "refused",
        /// `after` is not the newest membership of this account. Nothing was stored.
        Stale = "stale",
    }
);
wire_enum!(
    /// The answer to an introduction.
    Reply {
        /// Wants to meet.
        Interested = "interested",
        /// Not now.
        NotNow = "not_now",
    }
);
wire_enum!(
    /// Why there is no introduction to show.
    NoIntroduction {
        /// Introductions are switched off in the membership, or it is paused.
        SwitchedOff = "switched_off",
        /// Fewer than [`NEEDED_ANSWERS`] answers.
        NotEnoughAnswers = "not_enough_answers",
        /// The next round decides.
        Waiting = "waiting",
    }
);
wire_enum!(
    /// Why somebody reports an introduction.
    ReportReason {
        /// Spam.
        Spam = "spam",
        /// Harassment.
        Harassment = "harassment",
        /// The person seems to be under 18.
        Underage = "underage",
        /// Unwanted sexual content.
        Sexual = "sexual",
        /// A threat.
        Threat = "threat",
        /// Anything else.
        Other = "other",
    }
);

macro_rules! redacted_debug {
    ($($ty:ident),+ $(,)?) => { $(
        impl fmt::Debug for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($ty), "([REDACTED])"))
            }
        }
    )+ };
}
redacted_debug!(
    Profile,
    Membership,
    MembershipResponse,
    JoinRequest,
    JoinResponse,
    ProfileRequest,
    PausedRequest,
    IntroductionsRequest,
    Card,
    CardsResponse,
    AnswerItem,
    AnswersRequest,
    AnswerResult,
    SaveAnswersResponse,
    SavedAnswer,
    AnswersResponse,
    Introduction,
    IntroductionResponse,
    ReplyRequest,
    ReplyResponse,
    ReportRequest,
);

/// What somebody enters about themselves.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// 1 to 30 characters.
    pub nickname: String,
    /// 1 to 60 characters.
    pub city: String,
    /// Two lowercase letters, such as `en`.
    pub language: String,
    /// What they hope to find.
    pub intent: Intent,
    /// At most [`MAX_HUMOUR_TAGS`], each once.
    pub humour_tags: Vec<HumourTag>,
}

/// The caller's open membership.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    /// The ID of this membership period; never reused.
    pub id: Uuid,
    /// The caller's own profile.
    pub profile: Profile,
    /// Whether introductions are switched on.
    pub introductions: bool,
    /// Whether the membership is paused.
    pub paused: bool,
    /// The version of consent that was given.
    pub consent_version: String,
    /// Counts changes. A change names the generation it was made for.
    pub generation: i64,
}

/// Response body for `GET /v1/matching/membership`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MembershipResponse {
    /// The open membership, if there is one.
    pub membership: Option<Membership>,
    /// The newest membership period, open or closed. A join names it in `after`.
    pub newest: Option<Uuid>,
    /// Whether the adult answer is "no".
    pub refused: bool,
    /// Likes and passes stored in the open membership.
    pub answered: u32,
}

/// Request body for `POST /v1/matching/membership`. No field has a default.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    /// The newest membership period the device knows of; `null` if it knows none.
    #[serde(deserialize_with = "present")]
    pub after: Option<Uuid>,
    /// The result of the age check on the device. The birth date is never sent.
    pub adult: bool,
    /// The version of the consent text that was shown.
    pub consent_version: String,
    /// The separate choice to be introduced to other people.
    pub introductions: bool,
    /// Ignored and never stored when `adult` is false; `null` is then allowed.
    #[serde(deserialize_with = "present")]
    pub profile: Option<Profile>,
}

/// A field that may be `null` but must be there.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

/// Response body for `POST /v1/matching/membership`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinResponse {
    /// What happened.
    pub outcome: JoinOutcome,
    /// The open membership after `joined`.
    pub membership: Option<Membership>,
    /// The newest membership period after `stale`.
    pub newest: Option<Uuid>,
}

/// Request body for `PUT …/profile`. Answered with [`Membership`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRequest {
    /// The generation the change was made for.
    pub generation: i64,
    /// The whole new profile.
    pub profile: Profile,
}

/// Request body for `PUT …/paused`. Answered with [`Membership`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausedRequest {
    /// The generation the change was made for.
    pub generation: i64,
    /// The new state.
    pub paused: bool,
}

/// Request body for `PUT …/introductions`. Answered with [`Membership`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntroductionsRequest {
    /// The generation the change was made for.
    pub generation: i64,
    /// The new state.
    pub introductions: bool,
}

/// One meme of the common deck.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// The card.
    pub id: Uuid,
    /// Its place in the deck.
    pub position: i32,
    /// What the picture shows, for people who do not see it.
    pub description: String,
    /// SHA-256 of the picture, 64 lowercase hexadecimal digits.
    pub picture: String,
}

/// Response body for `GET …/cards?after={position}&limit={1..=50}`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardsResponse {
    /// Cards in deck order.
    pub cards: Vec<Card>,
    /// `after` for the next page; `null` on the last page.
    pub next_after: Option<i32>,
}

/// One answer to upload.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerItem {
    /// The card.
    pub card_id: Uuid,
    /// The answer.
    pub answer: CardAnswer,
    /// Only with a like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// Counts up on this device for this card, from 1.
    pub revision: i64,
}

/// Request body for `PUT …/answers`: at most [`MAX_ITEMS`], each card once.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswersRequest {
    /// The answers.
    pub answers: Vec<AnswerItem>,
}

/// What happened to one uploaded answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerResult {
    /// The card.
    pub card_id: Uuid,
    /// What happened.
    pub status: AnswerStatus,
}

/// Response body for `PUT …/answers`, in the order of the request.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveAnswersResponse {
    /// One result for each answer.
    pub results: Vec<AnswerResult>,
}

/// One stored answer of the caller.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAnswer {
    /// The card.
    pub card_id: Uuid,
    /// The answer.
    pub answer: CardAnswer,
    /// Only with a like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
}

/// Response body for `GET …/answers?after={card}&limit={1..=50}`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswersResponse {
    /// Answers in card ID order.
    pub answers: Vec<SavedAnswer>,
    /// `after` for the next page; `null` on the last page.
    pub next_after: Option<Uuid>,
}

/// An introduction as one person sees it. Never a score, a group or who the other person is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Introduction {
    /// The introduction.
    pub id: Uuid,
    /// The other person's nickname when the round ran.
    pub nickname: String,
    /// Up to three memes both liked, the same for both people.
    pub shared: Vec<Card>,
    /// RFC 3339 time at which it closes.
    pub closes_at: String,
    /// The caller's own answer. The other person's is never shown.
    pub reply: Option<Reply>,
    /// The ordinary chat, once both were interested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<ConversationId>,
}

/// Response body for `GET /v1/matching/introduction`: exactly one of the two is set.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntroductionResponse {
    /// The open introduction.
    pub introduction: Option<Introduction>,
    /// Why there is none.
    pub reason: Option<NoIntroduction>,
}

/// Request body for `PUT …/reply`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyRequest {
    /// The answer. It can be changed until there is a match or the introduction closes.
    pub reply: Reply,
}

/// Response body for `PUT …/reply`. `matched: false` never says why.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyResponse {
    /// Whether both are interested and a chat is open now.
    pub matched: bool,
    /// The ordinary chat, new or from before, after a match.
    pub conversation_id: Option<ConversationId>,
}

/// Request body for `POST …/report`. It also blocks the other person; answered with `204`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportRequest {
    /// The reason.
    pub reason: ReportReason,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    fn round_trip<T: DeserializeOwned + Serialize + fmt::Debug>(value: Value) -> T {
        let parsed: T = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), value);
        let debug = format!("{parsed:?}");
        assert!(debug.ends_with("([REDACTED])"), "{debug}");
        parsed
    }

    const ID: &str = "00000000-0000-0000-0000-000000000001";

    #[test]
    fn requests_and_responses_round_trip_without_showing_themselves() {
        let profile = json!({"nickname":"n","city":"c","language":"en","intent":"casual_talk","humour_tags":["dry"]});
        let member = json!({"id":ID,"profile":profile,"introductions":false,"paused":false,"consent_version":"1","generation":0});
        let card = json!({"id":ID,"position":1,"description":"d","picture":"00"});
        round_trip::<MembershipResponse>(
            json!({"membership":member,"newest":ID,"refused":false,"answered":3}),
        );
        round_trip::<JoinRequest>(
            json!({"after":null,"adult":true,"consent_version":"1","introductions":false,"profile":profile}),
        );
        round_trip::<JoinResponse>(json!({"outcome":"stale","membership":null,"newest":ID}));
        round_trip::<ProfileRequest>(json!({"generation":0,"profile":profile}));
        round_trip::<PausedRequest>(json!({"generation":0,"paused":true}));
        round_trip::<IntroductionsRequest>(json!({"generation":0,"introductions":true}));
        round_trip::<CardsResponse>(json!({"cards":[card],"next_after":null}));
        round_trip::<AnswersRequest>(
            json!({"answers":[{"card_id":ID,"answer":"like","tone":"so_me","revision":7},{"card_id":ID,"answer":"none","revision":8}]}),
        );
        round_trip::<SaveAnswersResponse>(json!({"results":[{"card_id":ID,"status":"unchanged"}]}));
        round_trip::<AnswersResponse>(
            json!({"answers":[{"card_id":ID,"answer":"pass"}],"next_after":ID}),
        );
        round_trip::<IntroductionResponse>(
            json!({"introduction":{"id":ID,"nickname":"n","shared":[card],"closes_at":"2026-12-26T00:00:00Z","reply":null},"reason":null}),
        );
        round_trip::<ReplyRequest>(json!({"reply":"not_now"}));
        round_trip::<ReplyResponse>(json!({"matched":true,"conversation_id":ID}));
        round_trip::<ReportRequest>(json!({"reason":"threat"}));
    }

    #[test]
    fn a_join_without_an_explicit_choice_is_refused() {
        let whole = json!({"after":null,"adult":true,"consent_version":"1","introductions":false,"profile":null});
        assert!(serde_json::from_value::<JoinRequest>(whole.clone()).is_ok());
        for field in [
            "after",
            "adult",
            "consent_version",
            "introductions",
            "profile",
        ] {
            let mut missing = whole.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<JoinRequest>(missing).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn future_values_and_fields_are_read_as_unknown() {
        let parsed: IntroductionResponse =
            serde_json::from_value(json!({"introduction":null,"reason":"later","extra":1}))
                .unwrap();
        assert_eq!(parsed.reason, Some(NoIntroduction::Unknown));
        assert_eq!(Tone::from_wire("later"), None);
        assert_eq!(
            Tone::from_wire(Tone::DarkButFunny.as_str()),
            Some(Tone::DarkButFunny)
        );
    }

    #[test]
    fn paths_are_filled() {
        let id = Uuid::parse_str(ID).unwrap();
        assert_eq!(
            paths::with_id(paths::ANSWERS, id),
            format!("/v1/matching/membership/{ID}/answers")
        );
        assert_eq!(paths::picture("ab"), "/v1/matching/pictures/ab");
    }
}
