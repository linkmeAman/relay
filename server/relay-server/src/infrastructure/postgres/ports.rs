//! PostgreSQL `AuthPorts` bundle (ARC-021, ARC-022, BE-035, BE-039).

use relay_domain::{SystemClock, UuidV7Generator};
use sqlx::PgPool;

use crate::{
    infrastructure::postgres::{
        PgTx, PgUnitOfWork,
        auth::{PgDeviceSessionRevoker, PgSessionRepository},
        conversations::PgConversationRepository,
        devices::PgDeviceRepository,
        email_codes::PgEmailCodeRepository,
        messaging::PgMessageRepository,
        outbox::PgOutboxWriter,
        sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        auth::{AuthPorts, SessionKicker, email::EmailSender},
        devices::DeviceService,
        messaging::MessagingPorts,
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
    email_codes: PgEmailCodeRepository,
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
            sessions: PgSessionRepository::new(pool.clone()),
            email_codes: PgEmailCodeRepository::new(pool),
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
    type EmailCodes = PgEmailCodeRepository;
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

    fn email_codes(&self) -> &Self::EmailCodes {
        &self.email_codes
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

/// Production `MessagingPorts` over PostgreSQL.
pub struct PgMessagingPorts {
    uow: PgUnitOfWork,
    messages: PgMessageRepository,
    conversations: PgConversationRepository,
    sync: PgSyncRepository,
    outbox: PgOutboxWriter,
    ids: UuidV7Generator,
    clock: SystemClock,
}

impl PgMessagingPorts {
    pub fn new(pool: PgPool) -> Self {
        Self {
            uow: PgUnitOfWork::new(pool),
            messages: PgMessageRepository,
            conversations: PgConversationRepository,
            sync: PgSyncRepository,
            outbox: PgOutboxWriter,
            ids: UuidV7Generator,
            clock: SystemClock,
        }
    }
}

impl MessagingPorts for PgMessagingPorts {
    type Uow = PgUnitOfWork;
    type Messages = PgMessageRepository;
    type Conversations = PgConversationRepository;
    type Sync = PgSyncRepository;
    type Outbox = PgOutboxWriter;
    type Ids = UuidV7Generator;
    type Clock = SystemClock;

    fn uow(&self) -> &Self::Uow {
        &self.uow
    }

    fn messages(&self) -> &Self::Messages {
        &self.messages
    }

    fn conversations(&self) -> &Self::Conversations {
        &self.conversations
    }

    fn sync(&self) -> &Self::Sync {
        &self.sync
    }

    fn outbox(&self) -> &Self::Outbox {
        &self.outbox
    }

    fn ids(&self) -> &Self::Ids {
        &self.ids
    }

    fn clock(&self) -> &Self::Clock {
        &self.clock
    }
}
