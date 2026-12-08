//! PostgreSQL message repository (ARC-022, BE-035).
use crate::{
    infrastructure::postgres::PgTx,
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
    sender_device_id: Uuid,
    client_message_id: Uuid,
    content_type: String,
    body: Option<Vec<u8>>,
    created_at: OffsetDateTime,
    parked_at: Option<OffsetDateTime>,
}
impl TryFrom<MessageRow> for StoredMessage {
    type Error = StorageError;
    fn try_from(row: MessageRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: MessageId(row.id),
            conversation_id: ConversationId(row.conversation_id),
            sequence_number: SequenceNumber(
                row.sequence_number.try_into().map_err(|_| StorageError)?,
            ),
            sender_id: UserId(row.sender_id),
            sender_device_id: DeviceId(row.sender_device_id),
            client_message_id: ClientMessageId(row.client_message_id),
            content_type: ContentType::parse(&row.content_type).map_err(|_| StorageError)?,
            body: MessageBody::new(
                String::from_utf8(row.body.ok_or(StorageError)?).map_err(|_| StorageError)?,
            )
            .map_err(|_| StorageError)?,
            created_at: row.created_at,
            parked_at: row.parked_at,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct PgMessageRepository;

impl MessageRepository<PgTx> for PgMessageRepository {
    async fn find_by_idempotency_key(
        &self,
        tx: &mut PgTx,
        sender: UserId,
        key: ClientMessageId,
    ) -> Result<Option<StoredMessage>, StorageError> {
        sqlx::query_as!(MessageRow, r#"SELECT id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body, created_at, parked_at FROM messages WHERE sender_id = $1 AND client_message_id = $2"#, sender.0, key.0)
            .fetch_optional(&mut **tx).await.map_err(|_| StorageError)?.map(TryInto::try_into).transpose()
    }
    async fn next_sequence(
        &self,
        tx: &mut PgTx,
        conversation: ConversationId,
    ) -> Result<SequenceNumber, StorageError> {
        let row = sqlx::query!(r#"UPDATE conversation_counters SET last_sequence = last_sequence + 1 WHERE conversation_id = $1 RETURNING last_sequence"#, conversation.0)
            .fetch_one(&mut **tx).await.map_err(|_| StorageError)?;
        Ok(SequenceNumber(
            row.last_sequence.try_into().map_err(|_| StorageError)?,
        ))
    }
    async fn insert_message(
        &self,
        tx: &mut PgTx,
        message: &NewMessage,
        sequence: SequenceNumber,
    ) -> Result<StoredMessage, InsertMessageError> {
        let sequence: i64 = sequence.0.try_into().map_err(|_| StorageError)?;
        let row = sqlx::query_as!(MessageRow, r#"INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (sender_id, client_message_id) DO NOTHING RETURNING id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body, created_at, parked_at"#, message.id.0, message.conversation_id.0, sequence, message.sender_id.0, message.sender_device_id.0, message.client_message_id.0, message.content_type.as_str(), message.body.as_str().as_bytes())
            .fetch_optional(&mut **tx).await.map_err(|_| StorageError)?.ok_or(InsertMessageError::DuplicateKey)?;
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
        let rows = sqlx::query_as!(MessageRow, r#"SELECT id, conversation_id, sequence_number, sender_id, sender_device_id, client_message_id, content_type, body, created_at, parked_at FROM messages WHERE conversation_id = $1 AND ($2::bigint IS NULL OR sequence_number < $2) ORDER BY sequence_number DESC LIMIT $3"#, conversation.0, before, fetch_limit)
            .fetch_all(&mut **tx).await.map_err(|_| StorageError)?;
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
