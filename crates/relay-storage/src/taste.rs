//! Membership-scoped encrypted taste data.

use crate::{StorageError, Store};
use relay_domain::SessionId;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::fmt;

/// A locally stored answer and the revision last sent to the server.
#[derive(Clone, PartialEq, Eq)]
pub struct TasteAnswer {
    /// Card identifier.
    pub card_id: String,
    /// Wire answer.
    pub answer: String,
    /// Optional wire tone.
    pub tone: Option<String>,
    /// Revision on this device.
    pub revision: i64,
    /// Last acknowledged revision.
    pub sent_revision: i64,
}

impl fmt::Debug for TasteAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TasteAnswer([REDACTED])")
    }
}

impl Store {
    /// The membership whose cached data is currently usable.
    pub fn taste_membership(&self) -> Result<Option<String>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT membership_id FROM taste_membership WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Sets the membership that `session_id` uses, deleting the data of any other period
    /// or session.
    pub fn set_taste_membership(
        &mut self,
        session_id: SessionId,
        membership: &str,
    ) -> Result<(), StorageError> {
        let session_id = session_id.to_string();
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM taste_membership WHERE session_id <> ?1 OR membership_id <> ?2",
            [session_id.as_str(), membership],
        )?;
        delete_orphans(&tx)?;
        tx.execute(
            "INSERT INTO taste_membership (id, session_id, membership_id) VALUES (1, ?1, ?2) ON CONFLICT(id) DO NOTHING",
            [session_id.as_str(), membership],
        )?;
        Ok(tx.commit()?)
    }

    /// Saves one answer, incrementing its revision atomically.
    pub fn save_taste_answer(
        &self,
        membership: &str,
        card: &str,
        answer: &str,
        tone: Option<&str>,
    ) -> Result<(), StorageError> {
        let changed = self.conn.execute(
            "INSERT INTO taste_answers (membership_id, card_id, answer, tone, revision) SELECT ?1, ?2, ?3, ?4, 1 WHERE EXISTS (SELECT 1 FROM taste_membership WHERE id = 1 AND membership_id = ?1) ON CONFLICT(membership_id, card_id) DO UPDATE SET answer = excluded.answer, tone = excluded.tone, revision = taste_answers.revision + 1",
            params![membership, card, answer, tone],
        )?;
        if changed == 0 {
            return Err(StorageError::Database);
        }
        Ok(())
    }

    /// Reads answers for one membership in card order, optionally only unsent ones.
    pub fn taste_answers(
        &self,
        membership: &str,
        unsent: bool,
    ) -> Result<Vec<TasteAnswer>, StorageError> {
        let mut stmt = self.conn.prepare("SELECT card_id, answer, tone, revision, sent_revision FROM taste_answers WHERE membership_id = ?1 AND EXISTS (SELECT 1 FROM taste_membership WHERE id = 1 AND membership_id = ?1) AND (?2 = 0 OR revision > sent_revision) ORDER BY card_id")?;
        let rows = stmt.query_map(params![membership, unsent], |r| {
            Ok(TasteAnswer {
                card_id: r.get(0)?,
                answer: r.get(1)?,
                tone: r.get(2)?,
                revision: r.get(3)?,
                sent_revision: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Acknowledges a sent revision without acknowledging a later edit.
    pub fn confirm_taste_answer(
        &self,
        membership: &str,
        card: &str,
        revision: i64,
    ) -> Result<(), StorageError> {
        self.conn.execute("UPDATE taste_answers SET sent_revision = max(sent_revision, ?3) WHERE membership_id = ?1 AND card_id = ?2 AND revision >= ?3 AND EXISTS (SELECT 1 FROM taste_membership WHERE id = 1 AND membership_id = ?1)", params![membership, card, revision])?;
        Ok(())
    }

    /// Replaces the cached deck in one transaction.
    pub fn save_taste_cards(
        &mut self,
        membership: &str,
        cards: &[(String, i64, String)],
    ) -> Result<(), StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let active: Option<String> = tx
            .query_row(
                "SELECT membership_id FROM taste_membership WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if active.as_deref() != Some(membership) {
            return Err(StorageError::Database);
        }
        tx.execute(
            "DELETE FROM taste_cards WHERE membership_id = ?1",
            [membership],
        )?;
        for (id, position, card) in cards {
            tx.execute("INSERT INTO taste_cards (membership_id, card_id, position, card) VALUES (?1, ?2, ?3, ?4)", params![membership, id, position, card])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Reads the cached deck in server order.
    pub fn taste_cards(&self, membership: &str) -> Result<Vec<String>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT card FROM taste_cards WHERE membership_id = ?1 AND EXISTS (SELECT 1 FROM taste_membership WHERE id = 1 AND membership_id = ?1) ORDER BY position, card_id",
        )?;
        let rows = stmt.query_map([membership], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Reads a picture and records its use.
    pub fn taste_picture(
        &mut self,
        membership: &str,
        hash: &str,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let active: Option<String> = tx
            .query_row(
                "SELECT membership_id FROM taste_membership WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if active.as_deref() != Some(membership) {
            return Ok(None);
        }
        tx.execute("UPDATE taste_pictures SET last_use = (SELECT COALESCE(MAX(last_use), 0) + 1 FROM taste_pictures) WHERE membership_id = ?1 AND hash = ?2", params![membership, hash])?;
        let bytes = tx
            .query_row(
                "SELECT bytes FROM taste_pictures WHERE membership_id = ?1 AND hash = ?2",
                params![membership, hash],
                |r| r.get(0),
            )
            .optional()?;
        tx.commit()?;
        Ok(bytes)
    }

    /// Saves a bounded picture and evicts oldest pictures in the same transaction.
    pub fn save_taste_picture(
        &mut self,
        membership: &str,
        hash: &str,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        if bytes.len() > 300 * 1024 {
            return Err(StorageError::Corrupt);
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let active: Option<String> = tx
            .query_row(
                "SELECT membership_id FROM taste_membership WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if active.as_deref() != Some(membership) {
            return Err(StorageError::Database);
        }
        tx.execute("INSERT INTO taste_pictures (membership_id, hash, bytes, size, last_use) VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(last_use), 0) + 1 FROM taste_pictures)) ON CONFLICT(membership_id, hash) DO UPDATE SET bytes = excluded.bytes, size = excluded.size, last_use = excluded.last_use", params![membership, hash, bytes, bytes.len() as i64])?;
        while tx.query_row(
            "SELECT COALESCE(SUM(size), 0) FROM taste_pictures",
            [],
            |r| r.get::<_, i64>(0),
        )? > 40 * 1024 * 1024
        {
            tx.execute("DELETE FROM taste_pictures WHERE (membership_id, hash) = (SELECT membership_id, hash FROM taste_pictures ORDER BY last_use, membership_id, hash LIMIT 1)", [])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes all local taste data.
    pub fn clear_taste(&mut self) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM taste_membership", [])?;
        delete_orphans(&tx)?;
        Ok(tx.commit()?)
    }
}

/// Deletes everything that belongs to no stored membership any more.
pub(crate) fn delete_orphans(conn: &Connection) -> Result<(), StorageError> {
    conn.execute("DELETE FROM taste_answers WHERE membership_id NOT IN (SELECT membership_id FROM taste_membership)", [])?;
    conn.execute("DELETE FROM taste_cards WHERE membership_id NOT IN (SELECT membership_id FROM taste_membership)", [])?;
    conn.execute("DELETE FROM taste_pictures WHERE membership_id NOT IN (SELECT membership_id FROM taste_membership)", [])?;
    Ok(())
}
