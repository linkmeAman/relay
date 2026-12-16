//! PostgreSQL adapter for `UserRepository` (ARC-021, ARC-022, BE-035, BE-036).

use super::failure::storage_error;
use relay_domain::UserId;
use sqlx::{Acquire as _, PgPool, Postgres, Transaction};
use time::OffsetDateTime;

use crate::modules::users::{
    CreateUserOutcome, Email, Handle, LockedUser, NewUser, UserLookup, UserProfile, UserRecord,
    UserRepository, UsersError,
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
        let mut sp = tx
            .begin()
            .await
            .map_err(storage_error("users.create_begin"))?;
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
                sp.commit()
                    .await
                    .map_err(storage_error("users.create_commit"))?;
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
                    sp.rollback()
                        .await
                        .map_err(storage_error("users.create_rollback"))?;
                    Ok(outcome)
                } else {
                    let error = storage_error("users.create_insert")(err);
                    if let Err(rollback_err) = sp.rollback().await {
                        storage_error("users.create_rollback")(rollback_err);
                    }
                    Err(UsersError::Storage(error))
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
                .map_err(storage_error("users.find_by_handle"))?;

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
                .map_err(storage_error("users.find_by_email"))?;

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
        .map_err(storage_error("users.find_public_by_handle"))?;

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
        .map_err(storage_error("users.profile"))?;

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
        .map_err(storage_error("users.lock_active"))?;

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
        .map_err(storage_error("users.mark_email_verified"))?;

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
        .map_err(storage_error("users.update_password_hash"))?;

        Ok(res.rows_affected() > 0)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{
        infrastructure::postgres::{
            devices::PgDeviceRepository, email_codes::PgEmailCodeRepository,
        },
        modules::devices::DeviceRepository,
    };
    use sqlx::postgres::PgPoolOptions;
    use tracing::Subscriber;
    use tracing_subscriber::{Layer, layer::Context, prelude::*};

    struct Capture(Arc<Mutex<Vec<String>>>);
    impl<S: Subscriber> Layer<S> for Capture {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            struct Fields(String);
            impl tracing::field::Visit for Fields {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    self.0.push_str(&format!("{}={value:?} ", field.name()));
                }
            }
            let mut fields = Fields(String::new());
            event.record(&mut fields);
            self.0.lock().expect("capture lock").push(fields.0);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn closed_pool_failures_are_logged_without_bound_values() {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .expect("pool");
        pool.close().await;
        let events = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(Capture(events.clone()));
        let _guard = tracing::subscriber::set_default(subscriber);
        let handle = Handle::parse("secret_handle").expect("handle");
        let user = PgUserRepository::new(pool.clone());
        assert!(matches!(
            user.find(UserLookup::Handle(&handle)).await,
            Err(UsersError::Storage(_))
        ));
        assert!(matches!(
            PgDeviceRepository::new(pool.clone())
                .list_active(UserId(sqlx::types::Uuid::nil()))
                .await,
            Err(crate::modules::devices::DevicesError::Storage(_))
        ));
        assert!(matches!(
            PgEmailCodeRepository::new(pool)
                .prune_email_codes(OffsetDateTime::UNIX_EPOCH, 1)
                .await,
            Err(crate::modules::auth::AuthError::Storage(_))
        ));
        let events = events.lock().expect("capture lock");
        for operation in [
            "users.find_by_handle",
            "devices.list_active",
            "email_codes.prune",
        ] {
            assert!(
                events
                    .iter()
                    .any(|event| event.contains(operation) && event.contains("pool_closed"))
            );
        }
        assert!(events.iter().all(|event| !event.contains("secret_handle")));
    }
}
