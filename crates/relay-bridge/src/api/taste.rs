//! Thin Memes commands (ADR-064 to ADR-066); the rules live in relay-core. No type
//! here has `Debug` output, so no name, answer or ID reaches a log (`SEC-001`).
#![forbid(unsafe_code)]
use super::{
    ACCOUNT_SWITCH, BridgeError,
    chat::{SignedInChat, signed_in_chat},
    guard_async,
};
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use relay_core::taste::{
    Card, CardAnswer, HumourTag, Intent, IntroductionResponse, IntroductionsRequest, JoinOutcome,
    JoinRequest, JoinResponse, Membership, PausedRequest, Profile, ProfileRequest, Reply,
    ReplyRequest, ReportReason, ReportRequest, TasteAccess, TasteService, Tone, Uuid,
};
use relay_core::{CoreError, EngineRuntime, NetworkAccountApi};
use std::{future::Future, sync::Arc};

/// What somebody entered about themselves. Choices are wire strings.
pub struct TasteProfileRow {
    /// Nickname.
    pub nickname: String,
    /// City.
    pub city: String,
    /// Two lowercase letters.
    pub language: String,
    /// What they hope to find.
    pub intent: String,
    /// Humour tags.
    pub humour_tags: Vec<String>,
}

/// The caller's open membership.
pub struct TasteMembershipRow {
    /// Membership period UUID.
    pub id: String,
    /// The caller's own profile.
    pub profile: TasteProfileRow,
    /// Whether introductions are switched on.
    pub introductions: bool,
    /// Whether the membership is paused.
    pub paused: bool,
    /// The generation a change names.
    pub generation: i64,
}

/// What the person may do in the area now.
pub struct TasteAccessRow {
    /// Whether the server permits the area.
    pub available: bool,
    /// With `available` false: the membership that can still be left.
    pub leave_id: Option<String>,
    /// With `available` false: the introduction that can still be reported.
    pub introduction_id: Option<String>,
    /// The open membership.
    pub membership: Option<TasteMembershipRow>,
    /// Whether the adult answer is "no".
    pub refused: bool,
    /// The newest membership period, which a join names.
    pub newest: Option<String>,
    /// Likes and passes stored in the open membership.
    pub answered: u32,
}

/// One meme of the deck.
pub struct TasteCardRow {
    /// Card UUID.
    pub id: String,
    /// Place in the deck.
    pub position: i32,
    /// What the picture shows.
    pub description: String,
    /// The hash that names the picture.
    pub picture: String,
}

/// One answer to a card, as wire strings.
pub struct TasteAnswerRow {
    /// Card UUID.
    pub card_id: String,
    /// The answer.
    pub answer: String,
    /// Only with a like.
    pub tone: Option<String>,
}

/// An introduction as one person sees it.
pub struct TasteIntroductionRow {
    /// Introduction UUID.
    pub id: String,
    /// The other person's nickname.
    pub nickname: String,
    /// Memes both liked.
    pub shared: Vec<TasteCardRow>,
    /// RFC 3339 time at which it closes.
    pub closes_at: String,
    /// The caller's own answer.
    pub reply: Option<String>,
    /// The chat, once both were interested.
    pub conversation_id: Option<String>,
}

/// The open introduction, or why there is none.
pub struct TasteIntroductionAnswer {
    /// The open introduction.
    pub introduction: Option<TasteIntroductionRow>,
    /// Why there is none.
    pub reason: Option<String>,
}

#[frb(ignore)]
fn id(value: &str) -> Result<Uuid, CoreError> {
    value.parse().map_err(|_| CoreError::InvalidInput)
}

#[frb(ignore)]
fn profile(row: TasteProfileRow) -> Result<Profile, CoreError> {
    Ok(Profile {
        nickname: row.nickname,
        city: row.city,
        language: row.language,
        intent: Intent::from_wire(&row.intent).ok_or(CoreError::InvalidInput)?,
        humour_tags: row
            .humour_tags
            .iter()
            .map(|tag| HumourTag::from_wire(tag).ok_or(CoreError::InvalidInput))
            .collect::<Result<_, _>>()?,
    })
}

#[frb(ignore)]
fn membership_row(membership: Membership) -> TasteMembershipRow {
    let Profile {
        nickname,
        city,
        language,
        intent,
        humour_tags,
    } = membership.profile;
    TasteMembershipRow {
        id: membership.id.to_string(),
        profile: TasteProfileRow {
            nickname,
            city,
            language,
            intent: intent.as_str().into(),
            humour_tags: humour_tags.iter().map(|tag| tag.as_str().into()).collect(),
        },
        introductions: membership.introductions,
        paused: membership.paused,
        generation: membership.generation,
    }
}

#[frb(ignore)]
fn access_row(access: TasteAccess) -> TasteAccessRow {
    let (membership, refused, newest, answered) = match access.membership {
        Some(found) => (
            found.membership,
            found.refused,
            found.newest,
            found.answered,
        ),
        None => (None, false, None, 0),
    };
    let status = access.status.as_ref();
    TasteAccessRow {
        available: status.is_some_and(|status| status.available),
        leave_id: status
            .and_then(|status| status.membership_id)
            .map(|id| id.to_string()),
        introduction_id: status
            .and_then(|status| status.introduction_id)
            .map(|id| id.to_string()),
        membership: membership.map(membership_row),
        refused,
        newest: newest.map(|id| id.to_string()),
        answered,
    }
}

// The answer to a join holds no count; the deck counts the answers itself.
// `stale` stored nothing, so it is a failure.
#[frb(ignore)]
fn join_row(response: JoinResponse) -> Result<TasteAccessRow, CoreError> {
    if response.outcome == JoinOutcome::Stale {
        return Err(CoreError::Stale);
    }
    Ok(TasteAccessRow {
        available: response.outcome != JoinOutcome::Unknown,
        leave_id: None,
        introduction_id: None,
        membership: response.membership.map(membership_row),
        refused: response.outcome == JoinOutcome::Refused,
        newest: response.newest.map(|id| id.to_string()),
        answered: 0,
    })
}

#[frb(ignore)]
fn card_row(card: Card) -> TasteCardRow {
    TasteCardRow {
        id: card.id.to_string(),
        position: card.position,
        description: card.description,
        picture: card.picture,
    }
}

#[frb(ignore)]
fn introduction_row(response: IntroductionResponse) -> TasteIntroductionAnswer {
    TasteIntroductionAnswer {
        introduction: response.introduction.map(|found| TasteIntroductionRow {
            id: found.id.to_string(),
            nickname: found.nickname,
            shared: found.shared.into_iter().map(card_row).collect(),
            closes_at: found.closes_at,
            reply: found.reply.map(|reply| reply.as_str().into()),
            conversation_id: found.conversation_id.map(|id| id.to_string()),
        }),
        reason: response.reason.map(|reason| reason.as_str().into()),
    }
}

// Unlike the chat commands these let an account switch pass once they have the service, so a
// picture download can't hold up a sign-out. They need no longer protection: the service
// belongs to one session, takes only that session's tokens and counts no answer that comes
// after its sign-out has begun. Ending the session closes it, which cuts off what runs.
#[frb(ignore)]
async fn with_taste<T, F>(
    action: impl FnOnce(Arc<TasteService<NetworkAccountApi>>) -> F,
) -> Result<T, BridgeError>
where
    F: Future<Output = Result<T, CoreError>>,
{
    let (account, stamp, taste) = {
        let _fetching = ACCOUNT_SWITCH.read().await;
        let SignedInChat { account, stamp, .. } = signed_in_chat().await?;
        (account, stamp, EngineRuntime::global()?.taste().await?)
    };
    let result = action(taste).await;
    if account.active_stamp().await.ok() != Some(stamp) {
        return Err(CoreError::NotSignedIn.into());
    }
    Ok(result?)
}

/// Ask what this person may do in the area.
pub async fn taste_access() -> Result<TasteAccessRow, BridgeError> {
    guard_async(with_taste(|taste| async move {
        Ok(access_row(taste.access().await?))
    }))
    .await
}

/// Join, or record that the person is not an adult; then `profile` is not sent.
pub async fn taste_join(
    after: Option<String>,
    adult: bool,
    consent_version: String,
    introductions: bool,
    entered: Option<TasteProfileRow>,
) -> Result<TasteAccessRow, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let request = JoinRequest {
            after: after.as_deref().map(id).transpose()?,
            adult,
            consent_version,
            introductions,
            profile: entered.filter(|_| adult).map(profile).transpose()?,
        };
        join_row(taste.join(request).await?)
    }))
    .await
}

/// Replace the profile of the given generation.
pub async fn taste_update_profile(
    membership_id: String,
    generation: i64,
    entered: TasteProfileRow,
) -> Result<TasteMembershipRow, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let request = ProfileRequest {
            generation,
            profile: profile(entered)?,
        };
        Ok(membership_row(
            taste.profile(id(&membership_id)?, request).await?,
        ))
    }))
    .await
}

/// Pause or resume the membership of the given generation.
pub async fn taste_set_paused(
    membership_id: String,
    generation: i64,
    paused: bool,
) -> Result<TasteMembershipRow, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let request = PausedRequest { generation, paused };
        Ok(membership_row(
            taste.paused(id(&membership_id)?, request).await?,
        ))
    }))
    .await
}

/// Switch introductions of the given generation on or off.
pub async fn taste_set_introductions(
    membership_id: String,
    generation: i64,
    introductions: bool,
) -> Result<TasteMembershipRow, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let request = IntroductionsRequest {
            generation,
            introductions,
        };
        Ok(membership_row(
            taste.introductions(id(&membership_id)?, request).await?,
        ))
    }))
    .await
}

/// Leave; this phone forgets the period once the server confirmed it.
pub async fn taste_leave(membership_id: String) -> Result<(), BridgeError> {
    guard_async(with_taste(|taste| async move {
        taste.leave(id(&membership_id)?).await
    }))
    .await
}

/// The whole deck in order, from the server or, offline, from this phone.
pub async fn taste_deck(membership_id: String) -> Result<Vec<TasteCardRow>, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let cards = taste.deck(id(&membership_id)?).await?;
        Ok(cards.into_iter().map(card_row).collect())
    }))
    .await
}

/// The bytes of a card picture.
pub async fn taste_picture(hash: String) -> Result<Vec<u8>, BridgeError> {
    guard_async(with_taste(|taste| async move { taste.picture(hash).await })).await
}

/// Every answer of this person, with the ones not sent yet.
pub async fn taste_answers(membership_id: String) -> Result<Vec<TasteAnswerRow>, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let answers = taste.answers(id(&membership_id)?).await?;
        Ok(answers
            .into_iter()
            .map(|saved| TasteAnswerRow {
                card_id: saved.card_id.to_string(),
                answer: saved.answer.as_str().into(),
                tone: saved.tone.map(|tone| tone.as_str().into()),
            })
            .collect())
    }))
    .await
}

/// Keep an answer on this phone; sending goes on by itself.
pub async fn taste_answer(
    membership_id: String,
    entered: TasteAnswerRow,
) -> Result<(), BridgeError> {
    guard_async(with_taste(|taste| async move {
        let answer = CardAnswer::from_wire(&entered.answer).ok_or(CoreError::InvalidInput)?;
        let tone = entered
            .tone
            .map(|tone| Tone::from_wire(&tone).ok_or(CoreError::InvalidInput))
            .transpose()?;
        taste
            .answer(id(&membership_id)?, id(&entered.card_id)?, answer, tone)
            .await
    }))
    .await
}

/// Try again now to send what waits.
pub async fn taste_flush() -> Result<(), BridgeError> {
    guard_async(with_taste(|taste| async move { taste.flush().await })).await
}

/// The open introduction, or why there is none.
pub async fn taste_introduction() -> Result<TasteIntroductionAnswer, BridgeError> {
    guard_async(with_taste(|taste| async move {
        Ok(introduction_row(taste.introduction().await?))
    }))
    .await
}

/// Reply to an introduction; the chat when both are interested.
pub async fn taste_reply(
    introduction_id: String,
    reply: String,
) -> Result<Option<String>, BridgeError> {
    guard_async(with_taste(|taste| async move {
        let request = ReplyRequest {
            reply: Reply::from_wire(&reply).ok_or(CoreError::InvalidInput)?,
        };
        let answer = taste.reply(id(&introduction_id)?, request).await?;
        Ok(answer
            .conversation_id
            .filter(|_| answer.matched)
            .map(|chat| chat.to_string()))
    }))
    .await
}

/// Report an introduction; the server also blocks the other person.
pub async fn taste_report(introduction_id: String, reason: String) -> Result<(), BridgeError> {
    guard_async(with_taste(|taste| async move {
        let request = ReportRequest {
            reason: ReportReason::from_wire(&reason).ok_or(CoreError::InvalidInput)?,
        };
        taste.report(id(&introduction_id)?, request).await
    }))
    .await
}

/// Whether answers wait on this phone to be sent, now and after every change.
/// Ends when the Memes service is closed.
pub async fn taste_unsent_stream(sink: StreamSink<bool>) -> Result<(), BridgeError> {
    guard_async(async {
        let token = EngineRuntime::global()?.cancellation_token()?;
        // Only the receiver is kept, so the service can close.
        let mut unsent = {
            let _session = ACCOUNT_SWITCH.read().await;
            EngineRuntime::global()?.taste().await?.watch_unsent()
        };
        loop {
            if sink.add(*unsent.borrow_and_update()).is_err() {
                return Ok(());
            }
            tokio::select! {
                biased;
                _ = token.cancelled() => return Ok(()),
                changed = unsent.changed() => if changed.is_err() { return Ok(()); },
            }
        }
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use relay_core::http::MatchingStatusResponse;
    use relay_core::taste::{Introduction, MembershipResponse, NoIntroduction};

    const ID: &str = "00000000-0000-0000-0000-000000000001";

    fn row() -> TasteProfileRow {
        TasteProfileRow {
            nickname: "n".into(),
            city: "c".into(),
            language: "en".into(),
            intent: "casual_talk".into(),
            humour_tags: vec!["dry".into(), "puns".into()],
        }
    }

    fn membership() -> Membership {
        Membership {
            id: ID.parse().unwrap(),
            profile: profile(row()).unwrap(),
            introductions: true,
            paused: false,
            consent_version: "1".into(),
            generation: 3,
        }
    }

    #[test]
    fn profile_goes_both_ways_and_unknown_choices_are_refused() {
        let out = membership_row(membership());
        assert_eq!((out.id.as_str(), out.generation), (ID, 3));
        assert_eq!((out.introductions, out.paused), (true, false));
        assert_eq!(out.profile.intent, "casual_talk");
        assert_eq!(out.profile.humour_tags, ["dry", "puns"]);
        for wrong in [
            TasteProfileRow {
                intent: "unknown".into(),
                ..row()
            },
            TasteProfileRow {
                humour_tags: vec!["later".into()],
                ..row()
            },
        ] {
            assert!(matches!(profile(wrong), Err(CoreError::InvalidInput)));
        }
        assert!(matches!(id("m-1"), Err(CoreError::InvalidInput)));
    }

    #[test]
    fn a_closed_area_keeps_what_can_be_left_and_reported() {
        let out = access_row(TasteAccess {
            status: Some(MatchingStatusResponse {
                available: false,
                membership_id: Some(ID.parse().unwrap()),
                introduction_id: Some(ID.parse().unwrap()),
            }),
            membership: None,
        });
        assert!(!out.available);
        assert_eq!(out.leave_id.as_deref(), Some(ID));
        assert_eq!(out.introduction_id.as_deref(), Some(ID));
        assert!(out.membership.is_none());
    }

    #[test]
    fn no_status_is_a_closed_area() {
        let out = access_row(TasteAccess {
            status: None,
            membership: None,
        });
        assert!(!out.available && out.leave_id.is_none() && out.introduction_id.is_none());
    }

    #[test]
    fn access_and_join_carry_the_membership_state() {
        let out = access_row(TasteAccess {
            status: Some(MatchingStatusResponse {
                available: true,
                membership_id: None,
                introduction_id: None,
            }),
            membership: Some(MembershipResponse {
                membership: Some(membership()),
                newest: Some(ID.parse().unwrap()),
                refused: false,
                answered: 7,
            }),
        });
        assert!(out.available && out.membership.is_some());
        assert_eq!((out.newest.as_deref(), out.answered), (Some(ID), 7));
        for (outcome, available, refused) in [
            (JoinOutcome::Joined, true, false),
            (JoinOutcome::Refused, true, true),
            (JoinOutcome::Unknown, false, false),
        ] {
            let out = join_row(JoinResponse {
                outcome,
                membership: None,
                newest: None,
            })
            .unwrap();
            assert_eq!((out.available, out.refused), (available, refused));
        }
    }

    #[test]
    fn a_stale_join_is_the_stale_failure() {
        let out = join_row(JoinResponse {
            outcome: JoinOutcome::Stale,
            membership: None,
            newest: Some(ID.parse().unwrap()),
        });
        assert!(matches!(out, Err(CoreError::Stale)));
    }

    #[test]
    fn introduction_and_cards_map_every_field() {
        let card = Card {
            id: ID.parse().unwrap(),
            position: 2,
            description: "d".into(),
            picture: "p".into(),
        };
        let out = introduction_row(IntroductionResponse {
            introduction: Some(Introduction {
                id: ID.parse().unwrap(),
                nickname: "n".into(),
                shared: vec![card],
                closes_at: "2027-01-01T00:00:00Z".into(),
                reply: Some(Reply::NotNow),
                conversation_id: Some(ID.parse().unwrap()),
            }),
            reason: None,
        });
        let found = out.introduction.unwrap();
        assert_eq!(found.reply.as_deref(), Some("not_now"));
        assert_eq!(found.conversation_id.as_deref(), Some(ID));
        assert_eq!(
            (found.shared[0].position, found.shared[0].picture.as_str()),
            (2, "p")
        );
        let none = introduction_row(IntroductionResponse {
            introduction: None,
            reason: Some(NoIntroduction::Unknown),
        });
        assert_eq!(none.reason.as_deref(), Some("unknown"));
    }
}
