//! PostgreSQL adapter for `UserRepository` (ARC-021, ARC-022, BE-035, BE-036).

use relay_domain::UserId;
use sqlx::{Acquire as _, PgPool, Postgres, Transaction};
use time::OffsetDateTime;

use crate::modules::{
    uow::StorageError,
    users::{
        CreateUserOutcome, Email, Handle, LockedUser, NewUser, UserLookup, UserProfile, UserRecord,
        UserRepository, UsersError,
    },
};

const HANDLE_UNIQUE_CONSTRAINT: &str = "users_handle_key";
const EMAIL_LOWER_UNIQUE_INDEX: &str = "users_email_lower_uidx";

/// PostgreSQL-backed implementation of [`UserRepository`].
#[derive(Clone)]
pub struct PgUserRepository {
    pool: PgPool,
}

impl PgUserRepository {
    /// Creates a new repository backed by `pool`.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn into_user_record(
    id: sqlx::types::Uuid,
    email: String,
    password_hash: String,
    email_verified_at: Option<OffsetDateTime>,
    deleted_at: Option<OffsetDateTime>,
) -> Result<UserRecord, UsersError> {
    Ok(UserRecord {
        id: UserId(id),
        email: Email::parse(&email)?,
        password_hash,
        email_verified_at,
        deleted_at,
    })
}

impl<'t> UserRepository<Transaction<'t, Postgres>> for PgUserRepository {
    async fn create(
        &self,
        tx: &mut Transaction<'t, Postgres>,
        user: NewUser,
    ) -> Result<CreateUserOutcome, UsersError> {
        // Savepoint keeps the caller's transaction usable if a unique constraint rejects the insert.
        let mut sp = tx.begin().await.map_err(|_| StorageError)?;
        let res = sqlx::query!(
            r#"
            INSERT INTO users (id, handle, email, password_hash)
            VALUES ($1, $2, $3, $4)
            "#,
            user.id.0,
            user.handle.as_str(),
            user.email.as_str(),
            user.password_hash,
        )
        .execute(&mut *sp)
        .await;

        match res {
            Ok(_) => {
                sp.commit().await.map_err(|_| StorageError)?;
                Ok(CreateUserOutcome::Created)
            }
            Err(err) => {
                let outcome = match err.as_database_error() {
                    Some(db_err) if db_err.code().as_deref() == Some("23505") => {
                        match db_err.constraint() {
                            Some(HANDLE_UNIQUE_CONSTRAINT) => Some(CreateUserOutcome::HandleTaken),
                            Some(EMAIL_LOWER_UNIQUE_INDEX) => Some(CreateUserOutcome::EmailTaken),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(outcome) = outcome {
                    sp.rollback().await.map_err(|_| StorageError)?;
                    Ok(outcome)
                } else {
                    let _ = sp.rollback().await;
                    Err(UsersError::Storage(StorageError))
                }
            }
        }
    }

    async fn find(&self, lookup: UserLookup<'_>) -> Result<Option<UserRecord>, UsersError> {
        match lookup {
            UserLookup::Handle(handle) => {
                let row = sqlx::query!(
                    r#"
                    SELECT id, email, password_hash, email_verified_at, deleted_at
                    FROM users
                    WHERE handle = $1
                    "#,
                    handle.as_str(),
                )
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| StorageError)?;

                row.map(|r| {
                    into_user_record(
                        r.id,
                        r.email,
                        r.password_hash,
                        r.email_verified_at,
                        r.deleted_at,
                    )
                })
                .transpose()
            }
            UserLookup::NormalizedEmail(normalized_email) => {
                let row = sqlx::query!(
                    r#"
                    SELECT id, email, password_hash, email_verified_at, deleted_at
                    FROM users
                    WHERE lower(email) = lower($1)
                    "#,
                    normalized_email,
                )
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| StorageError)?;

                row.map(|r| {
                    into_user_record(
                        r.id,
                        r.email,
                        r.password_hash,
                        r.email_verified_at,
                        r.deleted_at,
                    )
                })
                .transpose()
            }
        }
    }

    async fn find_public_by_handle(
        &self,
        handle: &Handle,
    ) -> Result<Option<(UserId, Handle)>, UsersError> {
        let row = sqlx::query!(
            r#"
            SELECT id, handle
            FROM users
            WHERE handle = $1
              AND email_verified_at IS NOT NULL
              AND deleted_at IS NULL
            "#,
            handle.as_str(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| StorageError)?;

        row.map(|r| Ok((UserId(r.id), Handle::parse(&r.handle)?)))
            .transpose()
    }

    async fn profile(&self, user_id: UserId) -> Result<Option<UserProfile>, UsersError> {
        let row = sqlx::query!(
            r#"
            SELECT id, handle, email, email_verified_at, created_at
            FROM users
            WHERE id = $1
              AND deleted_at IS NULL
            "#,
            user_id.0,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| StorageError)?;

        row.map(|r| {
            Ok(UserProfile {
                id: UserId(r.id),
                handle: Handle::parse(&r.handle)?,
                email: Email::parse(&r.email)?,
                email_verified_at: r.email_verified_at,
                created_at: r.created_at,
            })
        })
        .transpose()
    }

    async fn lock_active(
        &self,
        tx: &mut Transaction<'t, Postgres>,
        user_id: UserId,
    ) -> Result<Option<LockedUser>, UsersError> {
        let row = sqlx::query!(
            r#"
            SELECT password_hash, email_verified_at
            FROM users
            WHERE id = $1
              AND deleted_at IS NULL
            FOR UPDATE
            "#,
            user_id.0,
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(|_| StorageError)?;

        Ok(row.map(|r| LockedUser {
            password_hash: r.password_hash,
            email_verified: r.email_verified_at.is_some(),
        }))
    }

    async fn mark_email_verified(
        &self,
        tx: &mut Transaction<'t, Postgres>,
        user_id: UserId,
        at: OffsetDateTime,
    ) -> Result<bool, UsersError> {
        let res = sqlx::query!(
            r#"
            UPDATE users
            SET email_verified_at = COALESCE(email_verified_at, $2)
            WHERE id = $1
              AND deleted_at IS NULL
            "#,
            user_id.0,
            at,
        )
        .execute(&mut **tx)
        .await
        .map_err(|_| StorageError)?;

        Ok(res.rows_affected() > 0)
    }

    async fn update_password_hash(
        &self,
        tx: &mut Transaction<'t, Postgres>,
        user_id: UserId,
        hash: String,
    ) -> Result<bool, UsersError> {
        let res = sqlx::query!(
            r#"
            UPDATE users
            SET password_hash = $2
            WHERE id = $1
              AND deleted_at IS NULL
            "#,
            user_id.0,
            hash,
        )
        .execute(&mut **tx)
        .await
        .map_err(|_| StorageError)?;

        Ok(res.rows_affected() > 0)
    }
}
