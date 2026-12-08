//! PostgreSQL `AuthPorts` bundle (ARC-021, ARC-022, BE-035, BE-039).

use relay_domain::{SystemClock, UuidV7Generator};
use sqlx::PgPool;

use crate::{
    infrastructure::postgres::{
        PgTx, PgUnitOfWork,
        auth::{PgDeviceSessionRevoker, PgEmailTokenRepository, PgSessionRepository},
        devices::PgDeviceRepository,
        users::PgUserRepository,
    },
    modules::{
        auth::{AuthPorts, SessionKicker, email::EmailSender},
        devices::DeviceService,
        users::UserService,
    },
};

type PgDevices = DeviceService<
    PgUnitOfWork,
    PgDeviceRepository,
    PgDeviceSessionRevoker,
    SystemClock,
    UuidV7Generator,
>;

/// Production `AuthPorts` over PostgreSQL, with injected email sender and kicker.
pub struct PgAuthPorts<E: EmailSender + 'static, K: SessionKicker + 'static> {
    uow: PgUnitOfWork,
    users: UserService<PgUserRepository, PgTx>,
    devices: PgDevices,
    sessions: PgSessionRepository,
    email_tokens: PgEmailTokenRepository,
    email: E,
    clock: SystemClock,
    ids: UuidV7Generator,
    kicker: K,
}

impl<E: EmailSender + 'static, K: SessionKicker + 'static> PgAuthPorts<E, K> {
    pub fn new(pool: PgPool, email: E, kicker: K) -> Self {
        let uow = PgUnitOfWork::new(pool.clone());
        Self {
            users: UserService::new(PgUserRepository::new(pool.clone())),
            devices: DeviceService::new(
                uow.clone(),
                PgDeviceRepository::new(pool.clone()),
                PgDeviceSessionRevoker,
                SystemClock,
                UuidV7Generator,
            ),
            sessions: PgSessionRepository::new(pool),
            email_tokens: PgEmailTokenRepository::new(),
            email,
            clock: SystemClock,
            ids: UuidV7Generator,
            kicker,
            uow,
        }
    }
}

impl<E: EmailSender + 'static, K: SessionKicker + 'static> AuthPorts for PgAuthPorts<E, K> {
    type Uow = PgUnitOfWork;
    type Users = PgUserRepository;
    type Devices = PgDeviceRepository;
    type Revoker = PgDeviceSessionRevoker;
    type Sessions = PgSessionRepository;
    type EmailTokens = PgEmailTokenRepository;
    type Email = E;
    type Clock = SystemClock;
    type Ids = UuidV7Generator;
    type Kicker = K;

    fn uow(&self) -> &Self::Uow {
        &self.uow
    }

    fn users(&self) -> &UserService<Self::Users, PgTx> {
        &self.users
    }

    fn devices(&self) -> &PgDevices {
        &self.devices
    }

    fn sessions(&self) -> &Self::Sessions {
        &self.sessions
    }

    fn email_tokens(&self) -> &Self::EmailTokens {
        &self.email_tokens
    }

    fn email(&self) -> &Self::Email {
        &self.email
    }

    fn clock(&self) -> &Self::Clock {
        &self.clock
    }

    fn ids(&self) -> &Self::Ids {
        &self.ids
    }

    fn kicker(&self) -> &Self::Kicker {
        &self.kicker
    }
}
