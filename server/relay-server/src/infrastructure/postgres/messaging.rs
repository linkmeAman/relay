//! PostgreSQL message repository (ARC-022, BE-035).
use crate::modules::messaging::{CleanupMessages, RemainingMessages, RemovalMessages};
use crate::{
    infrastructure::postgres::{PgTx, failure::storage_error},
    modules::{
        messaging::{
            ContentType, HistoryPage, InsertMessageError, MessageBody, MessageRepository,
            NewMessage, StoredMessage,
        },
        uow::StorageError,
    },
};
use relay_domain::{ClientMessageId, ConversationId, DeviceId, MessageId, SequenceNumber, UserId};
use sqlx::types::Uuid;
use time::OffsetDateTime;

struct MessageRow {
    id: Uuid,
    conversation_id: Uuid,
    sequence_number: i64,
    sender_id: Uuid,
    sender_device_id: Option<Uuid>,
    client_message_id: Uuid,
    content_type: String,
    body: Option<Vec<u8>>,
    created_at: OffsetDateTime,
    parked_at: Option<OffsetDateTime>,
    author_deleted: bool,
}
impl TryFrom<MessageRow> for StoredMessage {
    type Error = StorageError;
    fn try_from(row: MessageRow) -> Result<Self, Self::Error> {
        let body = if row.author_deleted {
            MessageBody::new(String::new()).map_err(|_| StorageError)?
        } else {
            MessageBody::new(
                String::from_utf8(row.body.ok_or(StorageError)?).map_err(|_| StorageError)?,
            )
            .map_err(|_| StorageError)?
        };
        Ok(Self {
            id: MessageId(row.id),
            conversation_id: ConversationId(row.conversation_id),
            sequence_number: SequenceNumber(
                row.sequence_number.try_into().map_err(|_| StorageError)?,
            ),
            sender_id: UserId(row.sender_id),
            sender_device_id: row.sender_device_id.map(DeviceId),
            client_message_id: ClientMessageId(row.client_message_id),
            content_type: ContentType::parse(&row.content_type).map_err(|_| StorageError)?,
            body,
            created_at: row.created_at,
            parked_at: row.parked_at,
            author_deleted: row.author_deleted,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct PgMessageRepository;

impl CleanupMessages<PgTx> for PgMessageRepository {
    async fn park_batch(
        &self,
        tx: &mut PgTx,
        author: UserId,
        chat: ConversationId,
        batch: usize,
    ) -> Result<bool, StorageError> {
        let batch = i64::try_from(batch).map_err(|_| StorageError)?;
        sqlx::query!(r#"UPDATE messages SET parked_at = COALESCE(parked_at, now()), sender_device_id = NULL
            WHERE id IN (SELECT id FROM messages WHERE conversation_id = $1 AND sender_id = $2
              AND (parked_at IS NULL OR sender_device_id IS NOT NULL) ORDER BY sequence_number LIMIT $3)"#, chat.0, author.0, batch)
            .execute(&mut **tx).await.map_err(storage_error("messaging.cleanup_park"))?;
        let row = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM messages WHERE conversation_id = $1 AND sender_id = $2
            AND (parked_at IS NULL OR sender_device_id IS NOT NULL)) AS "exists!""#,
            chat.0,
            author.0
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(storage_error("messaging.cleanup_remaining"))?;
        Ok(row.exists)
    }
}

impl MessageRepository<PgTx> for PgMessageRepository {
    async fn find_by_idempotency_key(
        &self,
        tx: &mut PgTx,
        sender: UserId,
        key: ClientMessageId,
    ) -> Result<Option<StoredMessage>, StorageError> {
        sqlx::query_as!(MessageRow, r#"SELECT id, conversation_id, sequence_number, sender_id, sender_device_id AS "sender_device_id?", client_message_id, content_type, body, created_at, parked_at, false AS "author_deleted!" FROM messages WHERE sender_id = $1 AND client_message_id = $2"#, sender.0, key.0)
            .fetch_optional(&mut **tx).await.map_err(storage_error("messaging.find_by_idempotency_key"))?.map(TryInto::try_into).transpose()
    }
    async fn insert_message(
        &self,
        tx: &mut PgTx,
        message: &NewMessage,
        sequence: SequenceNumber,
    ) -> Result<StoredMessage, InsertMessageError> {
        let sequence: i64 = sequence.0.try_into().map_err(|_| StorageError)?;
        let row = sqlx::query_as!(MessageRow, r#"INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (sender_id, client_message_id) DO NOTHING RETURNING id, conversation_id, sequence_number, sender_id, sender_device_id AS "sender_device_id?", client_message_id, content_type, body, created_at, parked_at, false AS "author_deleted!""#, message.id.0, message.conversation_id.0, sequence, message.sender_id.0, message.sender_device_id.0, message.client_message_id.0, message.content_type.as_str(), message.body.as_str().as_bytes())
            .fetch_optional(&mut **tx).await.map_err(storage_error("messaging.insert_message"))?.ok_or(InsertMessageError::DuplicateKey)?;
        row.try_into().map_err(Into::into)
    }
    async fn history(
        &self,
        tx: &mut PgTx,
        conversation: ConversationId,
        before: Option<SequenceNumber>,
        limit: usize,
    ) -> Result<HistoryPage, StorageError> {
        if !(1..=100).contains(&limit) {
            return Err(StorageError);
        }
        let before = before.and_then(|value| i64::try_from(value.0).ok());
        let fetch_limit = i64::try_from(limit + 1).map_err(|_| StorageError)?;
        let rows = sqlx::query_as!(MessageRow, r#"SELECT m.id, m.conversation_id, m.sequence_number, m.sender_id, m.sender_device_id AS "sender_device_id?", m.client_message_id, m.content_type, CASE WHEN u.deleted_at IS NOT NULL THEN NULL ELSE m.body END AS "body?", m.created_at, m.parked_at, (u.deleted_at IS NOT NULL) AS "author_deleted!" FROM messages m JOIN users u ON u.id = m.sender_id WHERE m.conversation_id = $1 AND ($2::bigint IS NULL OR m.sequence_number < $2) ORDER BY m.sequence_number DESC LIMIT $3"#, conversation.0, before, fetch_limit)
            .fetch_all(&mut **tx).await.map_err(storage_error("messaging.history"))?;
        let mut messages: Vec<StoredMessage> = rows
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_, _>>()?;
        let next_before = if messages.len() > limit {
            messages.truncate(limit);
            messages.last().map(|m| m.sequence_number)
        } else {
            None
        };
        Ok(HistoryPage {
            messages,
            next_before,
        })
    }
}

impl RemovalMessages<PgTx> for PgMessageRepository {
    async fn devices_referenced(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM messages m JOIN devices d ON d.id = m.sender_device_id WHERE d.user_id = $1) AS "exists!""#, user.0)
            .fetch_one(&mut **tx).await.map_err(storage_error("messages.device_references"))?;
        Ok(row.exists)
    }
}

impl RemainingMessages<PgTx> for PgMessageRepository {
    async fn remaining(&self, tx: &mut PgTx, user: UserId) -> Result<bool, StorageError> {
        let row = sqlx::query!(r#"SELECT EXISTS (SELECT 1 FROM messages WHERE sender_id = $1 AND (parked_at IS NULL OR sender_device_id IS NOT NULL)) AS "present!""#, user.0).fetch_one(&mut **tx).await.map_err(storage_error("removal.remaining"))?;
        Ok(row.present)
    }
}
