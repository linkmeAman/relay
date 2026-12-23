# G2 Wave-2 Ports, Services, and Micro-Task Contract

Lane G · task P1 (`IDEA/DOC`) · branch `g2/p1` · base `dev/g2` @ `30aabc0` · `<= 250` lines.
Sources: `g2/CONTEXT.md` (§5, §6, §8, §9), `docs/design/g2-acceptance-matrix.md` (T1), `docs/security/g2-auth-threat-model.md` (T2), `docs/protocol/http-errors.md`, `02_architecture.md` (`ARC-019..025`), `03_solid.md` (`SOL-019..027`), `04_backend.md` (`BE-030..047`), `09_security_privacy.md` (`SEC-001..013`).

## 1. Module Boundaries & Unit-of-Work Shape (`ARC-019..025`, `BE-039`, `SOL-020/023/027`)

- Table writes stay strictly with their owner (`ARC-022`): `users` -> `users`, `devices` -> `devices`, `sessions` & `email_tokens` -> `auth`. `SessionRepository::is_active` and `rotate` may join `devices`/`users` read-only (`deleted_at IS NULL`, `revoked_at IS NULL`) in one indexed query (`CONTEXT §9`).
- Cross-module atomic writes pass `&mut Tx` (`PgTx` in `infrastructure/postgres/mod.rs`) through owner facades/ports (`ARC-024`, `BE-039`). Traits stay `<= 5` methods (`SOL-020`) and use native RPITIT (`impl Future + Send`, no `async_trait`).
- Time/IDs come from injected `relay_domain::{Clock, IdGenerator}` (`OffsetDateTime::from(clock.now().0)`, `Uuid` -> `UserId`/`DeviceId`/`SessionId`, `SOL-027`, `BE-038`). Argon2id uses `tokio::sync::Semaphore` (`max(available_parallelism, 2)`) + `spawn_blocking` (`BE-030`, `CONTEXT §9`); unknown/deleted handles verify against `DUMMY_PASSWORD_HASH` (`SEC-003`).

## 2. Port Signatures (`modules/*/ports.rs`)

```rust
// modules/users/ports.rs
pub enum UserLookup<'a> { Handle(&'a Handle), NormalizedEmail(&'a str) }
pub struct NewUser { pub id: UserId, pub handle: Handle, pub email: Email, pub password_hash: String }
pub struct UserRecord { pub id: UserId, pub email: Email, pub password_hash: String,
    pub email_verified_at: Option<OffsetDateTime>, pub deleted_at: Option<OffsetDateTime> }
pub enum CreateUserOutcome { Created, HandleTaken, EmailTaken }

pub trait UserRepository<Tx: Send>: Send + Sync {
    fn create(&self, tx: &mut Tx, user: NewUser) -> impl Future<Output = Result<CreateUserOutcome, UsersError>> + Send;
    fn find(&self, lookup: UserLookup<'_>) -> impl Future<Output = Result<Option<UserRecord>, UsersError>> + Send;
    fn lock_active(&self, tx: &mut Tx, user_id: UserId) -> impl Future<Output = Result<bool, UsersError>> + Send; // FOR UPDATE
    fn mark_email_verified(&self, tx: &mut Tx, user_id: UserId, at: OffsetDateTime) -> impl Future<Output = Result<bool, UsersError>> + Send;
    fn update_password_hash(&self, tx: &mut Tx, user_id: UserId, hash: String) -> impl Future<Output = Result<bool, UsersError>> + Send;
}
```

```rust
// modules/devices/ports.rs
pub struct NewDevice { pub id: DeviceId, pub user_id: UserId, pub platform: Platform,
    pub name: Option<DeviceName>, pub created_at: OffsetDateTime }
pub struct DeviceRow { pub id: DeviceId, pub platform: Platform, pub name: Option<String>,
    pub created_at: OffsetDateTime, pub last_seen_at: Option<OffsetDateTime> }

pub trait DeviceUnitOfWork: Send + Sync {
    type Tx: Send;
    fn begin(&self) -> impl Future<Output = Result<Self::Tx, DevicesError>> + Send;
    fn commit(&self, tx: Self::Tx) -> impl Future<Output = Result<(), DevicesError>> + Send;
    fn rollback(&self, tx: Self::Tx) -> impl Future<Output = Result<(), DevicesError>> + Send;
}
pub trait DeviceRepository<Tx: Send>: Send + Sync {
    fn count_active(&self, tx: &mut Tx, user_id: UserId) -> impl Future<Output = Result<usize, DevicesError>> + Send;
    fn insert(&self, tx: &mut Tx, device: NewDevice) -> impl Future<Output = Result<(), DevicesError>> + Send;
    fn list_active(&self, user_id: UserId) -> impl Future<Output = Result<Vec<DeviceRow>, DevicesError>> + Send;
    fn revoke_owned(&self, tx: &mut Tx, user_id: UserId, device_id: DeviceId, at: OffsetDateTime) -> impl Future<Output = Result<bool, DevicesError>> + Send;
}
pub trait DeviceSessionRevoker<Tx: Send>: Send + Sync {
    fn revoke_by_device(&self, tx: &mut Tx, device_id: DeviceId, at: OffsetDateTime) -> impl Future<Output = Result<(), DevicesError>> + Send;
}
```

```rust
// modules/auth/ports.rs
#[derive(Clone, Copy)]
pub enum EmailTokenPurpose { VerifyEmail, ResetPassword }
pub struct NewEmailToken { pub id: Uuid, pub user_id: UserId, pub purpose: EmailTokenPurpose,
    pub token_hash: [u8; 32], pub expires_at: OffsetDateTime, pub created_at: OffsetDateTime }
pub struct NewSession { pub id: SessionId, pub device_id: DeviceId, pub family_id: Uuid,
    pub refresh_token_hash: [u8; 32], pub expires_at: OffsetDateTime, pub created_at: OffsetDateTime }
pub enum RotateOutcome { Rotated { user_id: UserId, device_id: DeviceId, session_id: SessionId }, TokenReused, Invalid }

pub trait UnitOfWork: Send + Sync {
    type Tx: Send;
    fn begin(&self) -> impl Future<Output = Result<Self::Tx, AuthServiceError>> + Send;
    fn commit(&self, tx: Self::Tx) -> impl Future<Output = Result<(), AuthServiceError>> + Send;
    fn rollback(&self, tx: Self::Tx) -> impl Future<Output = Result<(), AuthServiceError>> + Send;
}
pub trait SessionRepository<Tx: Send>: Send + Sync {
    fn insert(&self, tx: &mut Tx, session: NewSession) -> impl Future<Output = Result<(), AuthServiceError>> + Send;
    fn rotate(&self, tx: &mut Tx, old_hash: &[u8; 32], next: NewSession, now: OffsetDateTime) -> impl Future<Output = Result<RotateOutcome, AuthServiceError>> + Send; // TokenReused revokes family in tx
    fn revoke_session(&self, session_id: SessionId, at: OffsetDateTime) -> impl Future<Output = Result<(), AuthServiceError>> + Send;
    fn revoke_all_for_user(&self, tx: &mut Tx, user_id: UserId, at: OffsetDateTime) -> impl Future<Output = Result<(), AuthServiceError>> + Send;
    fn is_active(&self, session_id: SessionId, now: OffsetDateTime) -> impl Future<Output = Result<bool, AuthServiceError>> + Send;
}
pub trait EmailTokenRepository<Tx: Send>: Send + Sync {
    fn issue(&self, tx: &mut Tx, token: NewEmailToken) -> impl Future<Output = Result<(), AuthServiceError>> + Send; // marks prior unused of same (user_id, purpose) used
    fn consume(&self, tx: &mut Tx, token_hash: &[u8; 32], purpose: EmailTokenPurpose, now: OffsetDateTime) -> impl Future<Output = Result<Option<UserId>, AuthServiceError>> + Send;
}
```

## 3. Facade & Service Public Methods (`CONTEXT §6`, `§8`, `§9`, `/v1/ws`)

```rust
// Shared DTOs (modules/auth/model.rs, modules/devices/model.rs)
pub struct AuthenticatedCaller { pub user_id: UserId, pub device_id: DeviceId, pub session_id: SessionId }
pub struct WsSession { pub caller: AuthenticatedCaller, pub expires_at: OffsetDateTime }
pub struct LoginResult {
    pub access_token: String, pub refresh_token: String, pub user_id: UserId,
    pub device_id: DeviceId, pub session_id: SessionId, pub access_expires_at: OffsetDateTime,
}
pub struct RefreshResult { pub access_token: String, pub refresh_token: String, pub access_expires_at: OffsetDateTime }
pub struct DeviceView {
    pub id: DeviceId, pub platform: Platform, pub name: Option<String>,
    pub created_at: OffsetDateTime, pub last_seen_at: Option<OffsetDateTime>, pub current: bool,
}
```

```rust
// modules/users/service.rs (re-exported via modules/users/mod.rs; auth writes users only via UserService)
impl<Tx: Send, R: UserRepository<Tx>> UserService<R, Tx> {
    pub async fn create_user(&self, tx: &mut Tx, user: NewUser) -> Result<CreateUserOutcome, UsersError>;
    pub async fn find(&self, lookup: UserLookup<'_>) -> Result<Option<UserRecord>, UsersError>;
    pub async fn lock_active(&self, tx: &mut Tx, user_id: UserId) -> Result<bool, UsersError>;
    pub async fn mark_email_verified(&self, tx: &mut Tx, user_id: UserId, at: OffsetDateTime) -> Result<bool, UsersError>;
    pub async fn update_password_hash(&self, tx: &mut Tx, user_id: UserId, hash: String) -> Result<bool, UsersError>;
}

// modules/devices/service.rs (re-exported via modules/devices/mod.rs)
impl<U: DeviceUnitOfWork, DR: DeviceRepository<U::Tx>, SR: DeviceSessionRevoker<U::Tx>, C: Clock, I: IdGenerator> DeviceService<U, DR, SR, C, I> {
    pub async fn register_device(&self, tx: &mut U::Tx, user_id: UserId, platform: Platform, name: Option<DeviceName>, at: OffsetDateTime) -> Result<DeviceId, DevicesError>;
    pub async fn list_devices(&self, caller: AuthenticatedCaller) -> Result<Vec<DeviceView>, DevicesError>; // GET /v1/devices
    pub async fn revoke_device(&self, caller: AuthenticatedCaller, device_id: DeviceId) -> Result<(), DevicesError>; // DELETE /v1/devices/{id}
}

// modules/auth/service.rs (re-exported via modules/auth/mod.rs; TokenKeyring::verify adds 30s exp/iat leeway)
impl<U: UnitOfWork, UR: UserRepository<U::Tx>, DU: DeviceUnitOfWork<Tx = U::Tx>, DR: DeviceRepository<U::Tx>,
     DSR: DeviceSessionRevoker<U::Tx>, SR: SessionRepository<U::Tx>, ER: EmailTokenRepository<U::Tx>,
     ES: EmailSender, C: Clock, I: IdGenerator> AuthService<U, UR, DU, DR, DSR, SR, ER, ES, C, I> {
    pub async fn register(&self, handle: Handle, email: Email, password: Password) -> Result<(), AuthServiceError>;
    pub async fn verify_email(&self, raw_token: &str) -> Result<(), AuthServiceError>;
    pub async fn login(&self, handle: Handle, password: Password, platform: Platform, device_name: Option<DeviceName>) -> Result<LoginResult, AuthServiceError>;
    pub async fn refresh(&self, raw_refresh_token: &str) -> Result<RefreshResult, AuthServiceError>; // commits tx on TokenReused
    pub async fn logout(&self, caller: AuthenticatedCaller) -> Result<(), AuthServiceError>;
    pub async fn request_password_reset(&self, raw_email: &str) -> Result<(), AuthServiceError>; // invalid email -> Ok(())
    pub async fn confirm_password_reset(&self, raw_token: &str, new_password: Password) -> Result<(), AuthServiceError>;
    pub async fn authenticate_bearer(&self, bearer_token: &str) -> Result<AuthenticatedCaller, AuthServiceError>;
    pub async fn authenticate_ws_upgrade(&self, bearer_token: &str) -> Result<WsSession, AuthServiceError>;
    pub async fn verify_ws_refresh(&self, current: &AuthenticatedCaller, bearer_token: &str) -> Result<OffsetDateTime, AuthServiceError>;
}
```

## 4. Module Error -> `ApiError` Mapping (`transport/http/error.rs`, `CONTEXT §8`)

| Source Error | Variant(s) | `ApiError` | HTTP | Code |
|---|---|---|---|---|
| `UsersError` | `InvalidHandle`, `InvalidEmail`, `PasswordTooShort`, `PasswordTooLong` | `InvalidRequest` | `400` | `invalid_request` |
| `UsersError` | `HandleTaken` *(wave-2)* | `HandleTaken` | `409` | `handle_taken` |
| `UsersError` | `Storage` *(wave-2)* | `Internal` | `500` | `internal` |
| `DevicesError` | `UnknownPlatform`, `InvalidName` | `InvalidRequest` | `400` | `invalid_request` |
| `DevicesError` | `LimitReached` | `DeviceLimit` | `409` | `device_limit` |
| `DevicesError` | `NotFound` | `NotFound` | `404` | `not_found` |
| `DevicesError` | `Storage` *(wave-2)* | `Internal` | `500` | `internal` |
| `AuthError` | `PasswordPolicy` | `InvalidRequest` | `400` | `invalid_request` |
| `AuthError` | `InvalidToken` (PASETO verify context) / (email token context) | via `AuthServiceError` | `401` / `400` | `unauthorized` / `invalid_token` |
| `AuthError` | `Random`, `PasswordHash` | `Internal` | `500` | `internal` |
| `EmailError` | `Configuration`, `InvalidMessage`, `Delivery` | `Internal` | `500` | `internal` |
| `AuthServiceError` *(wave-2)* | `InvalidRequest` | `InvalidRequest` | `400` | `invalid_request` |
| `AuthServiceError` *(wave-2)* | `InvalidEmailToken` | `InvalidToken` | `400` | `invalid_token` |
| `AuthServiceError` *(wave-2)* | `InvalidCredentials` | `InvalidCredentials` | `401` | `invalid_credentials` |
| `AuthServiceError` *(wave-2)* | `Unauthorized` | `Unauthorized` | `401` | `unauthorized` |
| `AuthServiceError` *(wave-2)* | `TokenReused` | `TokenReused` | `401` | `token_reused` |
| `AuthServiceError` *(wave-2)* | `EmailNotVerified` | `EmailNotVerified` | `403` | `email_not_verified` |
| `AuthServiceError` *(wave-2)* | `HandleTaken` | `HandleTaken` | `409` | `handle_taken` |
| `AuthServiceError` *(wave-2)* | `DeviceLimit` | `DeviceLimit` | `409` | `device_limit` |
| `AuthServiceError` *(wave-2)* | `Internal` | `Internal` | `500` | `internal` |

## 5. Wave-2 Micro-Task DAG (`<= 14` tasks, `<= 150` lines/task, disjoint files)

| ID | Summary | Files | Needs |
|---|---|---|---|
| `W2-01` | Users ports, `UserService` facade, `PgTx` & `PgUserRepository` | `modules/users/{ports,service,error,mod}.rs`, `infrastructure/postgres/{mod,users}.rs` | `–` |
| `W2-02` | Devices ports, `DeviceService` & `PgDeviceRepository` | `modules/devices/{ports,service,error,mod}.rs`, `infrastructure/postgres/devices.rs` | `W2-01` |
| `W2-03` | Auth ports, `UnitOfWork`, `PgSessionRepo` & `PgEmailTokenRepo` | `modules/auth/{ports,error,mod}.rs`, `infrastructure/postgres/auth.rs` | `W2-01`, `W2-02` |
| `W2-04` | Argon2 semaphore + dummy hash; PASETO 30s leeway | `modules/auth/{password,tokens}.rs` | `–` |
| `W2-05` | `AuthService` use cases & `AuthServiceError` | `modules/auth/service.rs`, `modules/auth/mod.rs` (extend) | `W2-02`, `W2-03`, `W2-04` |
| `W2-06` | `ApiError` `From` impls & Bearer auth middleware | `transport/http/{error,auth}.rs` | `W2-02`, `W2-05` |
| `W2-07` | HTTP handlers: `register`, `verify-email`, `password-reset/*` | `transport/http/auth_email.rs` | `W2-05`, `W2-06` |
| `W2-08` | HTTP handlers: `login`, `refresh`, `logout` | `transport/http/auth_session.rs` | `W2-05`, `W2-06` |
| `W2-09` | HTTP handlers: `GET /v1/devices`, `DELETE /v1/devices/{id}` | `transport/http/devices.rs` | `W2-02`, `W2-06` |
| `W2-10` | WS `/v1/ws` Bearer upgrade, `auth.refresh` & 30s grace (`4001`) | `transport/ws/{mod,auth}.rs` | `W2-05`, `W2-06` |
| `W2-11` | Config, router, `bootstrap.rs` wiring & `.sqlx/` prepare | `config/mod.rs`, `transport/{mod,http/mod}.rs`, `bootstrap.rs`, `.sqlx/` | `W2-07..W2-10` |
| `W2-12` | Acceptance tests: `REG-*`, `VER-*`, `LOG-*`, `REF-*`, `LGO-*`, `PRR-*`, `PRC-*` | `tests/auth_http.rs` | `W2-11` |
| `W2-13` | Acceptance tests: `DEV-*`, `DRVK-*`, `WS-*` (`4001`/`4002`), `OBS-01` | `tests/devices_ws.rs` | `W2-11` |

## 6. Open Questions (not decided by `CONTEXT.md`)

1. **`REL-016` message exchange scope (owner decision pending):** Never decided here; keep `W2-10` / `W2-13` scoped to WS auth/refresh/revocation until the owner decides minimal G2 message exchange vs G3.
2. **Live revocation bus (decided; implementation outstanding):** Accepted ADR-055 selects workspace `redis = "=1.8.5"`, defaults disabled, `tokio-comp` only, owned by `relay-server`; ADR-054 supplies revocation timing and recovery limits. `redis` is not yet in root `Cargo.toml`; in-process kicks do not satisfy cross-instance `user:{id}` control. Follow the [Redis outage runbook](../runbooks/redis-outage.md) and retain the first-PR evidence requirements in `13_workflow.md` (WF rules).
3. **Email delivery failure on `register`:** Clarify whether `register` rolls back the user if `EmailSender::send` fails or dispatches asynchronously via a bounded queue (`BE-032`, `T2 §2.4`).
4. **Startup env & SMTP TLS policy (`BE-047`, `T2 §2.6`):** Confirm env var names (`RELAY_PASETO_ACTIVE_KID`, `RELAY_PASETO_KEYS`, `RELAY_EMAIL_BASE_URL`, `RELAY_SMTP_URL`, `RELAY_SMTP_FROM`) and prod TLS/auth enforcement on `SmtpEmailSender`.
5. **`devices.last_seen_at`:** Clarify whether `last_seen_at` is set only at login or updated on `refresh` and `/v1/ws` upgrade.
