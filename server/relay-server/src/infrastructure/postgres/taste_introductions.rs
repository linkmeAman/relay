//! PostgreSQL introduction reads and writes (ADR-064, ADR-065).
use relay_domain::{ConversationId, UserId};
use relay_protocol::taste::{NoIntroduction, Reply};
use sqlx::types::Uuid;

use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        taste::{Card, Introduction, IntroductionRepository, IntroductionState},
        uow::StorageError,
    },
};

pub struct PgIntroductionRepository;

impl IntroductionRepository<PgTx> for PgIntroductionRepository {
    async fn current(
        &self,
        tx: &mut PgTx,
        user: UserId,
    ) -> Result<Option<Introduction>, StorageError> {
        let row = sqlx::query!(
            r#"SELECT i.id, s.other_nickname, s.reply, i.closes_at, tm.conversation_id AS "conversation_id?"
            FROM taste_introduction_sides s
            JOIN taste_introductions i ON i.id = s.introduction_id
            JOIN taste_memberships m ON m.id = s.membership_id AND m.left_at IS NULL
            JOIN users u ON u.id = s.user_id AND u.deleted_at IS NULL
            JOIN users peer ON peer.id = s.other_user_id AND peer.deleted_at IS NULL
            LEFT JOIN taste_matches tm ON tm.user_a = i.user_a AND tm.user_b = i.user_b
            WHERE s.user_id = $1 AND i.closes_at > clock_timestamp()
            ORDER BY i.created_at DESC, i.id DESC LIMIT 1"#,
            user.0
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("introductions.current"))?;
        let Some(row) = row else {
            return Ok(None);
        };
        let cards = sqlx::query!(
            r#"SELECT c.id, c.position, c.description, c.picture_hash
            FROM taste_introduction_likes l JOIN taste_cards c ON c.id = l.card_id
            WHERE l.introduction_id = $1 ORDER BY l.position"#,
            row.id
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(storage_error("introductions.cards"))?;
        let reply = row
            .reply
            .as_deref()
            .map(|value| Reply::from_wire(value).ok_or(StorageError))
            .transpose()?;
        Ok(Some(Introduction {
            id: row.id,
            nickname: row.other_nickname,
            closes_at: row.closes_at,
            reply,
            conversation: row.conversation_id.map(ConversationId),
            shared: cards
                .into_iter()
                .map(|c| Card {
                    id: c.id,
                    position: c.position,
                    description: c.description,
                    picture_hash: c.picture_hash,
                })
                .collect(),
        }))
    }
    async fn reason(
        &self,
        tx: &mut PgTx,
        user: UserId,
    ) -> Result<Option<NoIntroduction>, StorageError> {
        let row = sqlx::query!(r#"SELECT m.paused, m.introductions_enabled,
            (SELECT count(*) FROM taste_answers a JOIN taste_cards c ON c.id = a.card_id
             WHERE a.membership_id = m.id AND a.answer IN ('like', 'pass') AND c.withdrawn_at IS NULL) AS "answered!"
            FROM taste_memberships m JOIN users u ON u.id = m.user_id AND u.deleted_at IS NULL
            WHERE m.user_id = $1 AND m.left_at IS NULL"#, user.0)
            .fetch_optional(&mut **tx).await.map_err(storage_error("introductions.reason"))?;
        Ok(row.map(|r| {
            if r.paused || !r.introductions_enabled {
                NoIntroduction::SwitchedOff
            } else if r.answered < 20 {
                NoIntroduction::NotEnoughAnswers
            } else {
                NoIntroduction::Waiting
            }
        }))
    }
    async fn peer(
        &self,
        tx: &mut PgTx,
        user: UserId,
        id: Uuid,
    ) -> Result<Option<UserId>, StorageError> {
        let peer = sqlx::query_scalar!(
            r#"SELECT s.other_user_id FROM taste_introduction_sides s
            JOIN taste_introductions i ON i.id = s.introduction_id
            JOIN taste_memberships m ON m.id = s.membership_id AND m.left_at IS NULL
            JOIN users peer ON peer.id = s.other_user_id AND peer.deleted_at IS NULL
            WHERE s.user_id = $1 AND i.id = $2 AND i.closes_at > clock_timestamp()"#,
            user.0,
            id
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage_error("introductions.peer"))?;
        Ok(peer.map(UserId))
    }
    async fn state(
        &self,
        tx: &mut PgTx,
        user: UserId,
        id: Uuid,
    ) -> Result<Option<IntroductionState>, StorageError> {
        let row = sqlx::query!(r#"SELECT own.other_user_id,
            (other.reply = 'interested') AS "peer_interested?",
            COALESCE((ma.id IS NOT NULL AND mb.id IS NOT NULL AND NOT ma.paused AND NOT mb.paused
             AND ma.introductions_enabled AND mb.introductions_enabled
             AND sa.membership_id = i.membership_a AND sb.membership_id = i.membership_b), false) AS "eligible!",
            tm.conversation_id
            FROM taste_introductions i
            JOIN taste_introduction_sides own ON own.introduction_id = i.id AND own.user_id = $1
            JOIN taste_memberships mine ON mine.id = own.membership_id AND mine.left_at IS NULL
            JOIN users peer ON peer.id = own.other_user_id AND peer.deleted_at IS NULL
            LEFT JOIN taste_introduction_sides other ON other.introduction_id = i.id AND other.user_id = own.other_user_id
            LEFT JOIN taste_introduction_sides sa ON sa.introduction_id = i.id AND sa.user_id = i.user_a
            LEFT JOIN taste_introduction_sides sb ON sb.introduction_id = i.id AND sb.user_id = i.user_b
            LEFT JOIN taste_memberships ma ON ma.id = i.membership_a AND ma.user_id = i.user_a AND ma.left_at IS NULL
            LEFT JOIN taste_memberships mb ON mb.id = i.membership_b AND mb.user_id = i.user_b AND mb.left_at IS NULL
            LEFT JOIN taste_matches tm ON tm.user_a = i.user_a AND tm.user_b = i.user_b
            WHERE i.id = $2 AND i.closes_at > clock_timestamp()"#, user.0, id)
            .fetch_optional(&mut **tx).await.map_err(storage_error("introductions.state"))?;
        Ok(row.map(|r| IntroductionState {
            peer: UserId(r.other_user_id),
            eligible: r.eligible,
            peer_interested: r.peer_interested.unwrap_or(false),
            matched: r.conversation_id.map(ConversationId),
        }))
    }
    async fn save_reply(
        &self,
        tx: &mut PgTx,
        user: UserId,
        id: Uuid,
        reply: Reply,
    ) -> Result<bool, StorageError> {
        let result = sqlx::query!("UPDATE taste_introduction_sides SET reply = $3 WHERE introduction_id = $1 AND user_id = $2 AND EXISTS (SELECT 1 FROM taste_introductions i WHERE i.id = $1 AND i.closes_at > clock_timestamp())", id, user.0, reply.as_str())
            .execute(&mut **tx).await.map_err(storage_error("introductions.reply"))?;
        Ok(result.rows_affected() == 1)
    }
    async fn insert_match(
        &self,
        tx: &mut PgTx,
        id: Uuid,
        a: UserId,
        b: UserId,
        conversation: ConversationId,
    ) -> Result<bool, StorageError> {
        let result = sqlx::query!("INSERT INTO taste_matches (user_a, user_b, conversation_id, created_at) SELECT $1, $2, $3, clock_timestamp() FROM taste_introductions WHERE id = $4 AND closes_at > clock_timestamp()", a.0, b.0, conversation.0, id)
            .execute(&mut **tx).await.map_err(storage_error("introductions.match"))?;
        Ok(result.rows_affected() == 1)
    }
}
