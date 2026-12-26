//! PostgreSQL `AuthPorts` bundle (ARC-021, ARC-022, BE-035, BE-039).

use crate::modules::auth::DeletionPorts;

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
        receipts::PgDeliverySnapshotRepository,
        sync::PgSyncRepository,
        users::PgUserRepository,
    },
    modules::{
        auth::{AuthPorts, SessionKicker, email::EmailSender},
        devices::DeviceService,
        messaging::MessagingPorts,
        receipts::ReceiptsPorts,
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
    users: UserService<PgUserRepository, PgTx>,
    sync: PgSyncRepository,
    outbox: PgOutboxWriter,
    ids: UuidV7Generator,
    clock: SystemClock,
}

impl PgMessagingPorts {
    pub fn new(pool: PgPool) -> Self {
        Self {
            uow: PgUnitOfWork::new(pool.clone()),
            messages: PgMessageRepository,
            conversations: PgConversationRepository,
            users: UserService::new(PgUserRepository::new(pool)),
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
    type Users = PgUserRepository;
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

    fn users(&self) -> &UserService<Self::Users, PgTx> {
        &self.users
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

/// Production `ReceiptsPorts` over PostgreSQL.
pub struct PgReceiptsPorts {
    uow: PgUnitOfWork,
    devices: PgDeviceRepository,
    conversations: PgConversationRepository,
    sync: PgSyncRepository,
    snapshots: PgDeliverySnapshotRepository,
    outbox: PgOutboxWriter,
}

impl PgReceiptsPorts {
    pub fn new(pool: PgPool) -> Self {
        Self {
            uow: PgUnitOfWork::new(pool.clone()),
            devices: PgDeviceRepository::new(pool),
            conversations: PgConversationRepository,
            sync: PgSyncRepository,
            snapshots: PgDeliverySnapshotRepository,
            outbox: PgOutboxWriter,
        }
    }
}

impl ReceiptsPorts for PgReceiptsPorts {
    type Uow = PgUnitOfWork;
    type Devices = PgDeviceRepository;
    type Conversations = PgConversationRepository;
    type Sync = PgSyncRepository;
    type Snapshots = PgDeliverySnapshotRepository;
    type Outbox = PgOutboxWriter;

    fn uow(&self) -> &Self::Uow {
        &self.uow
    }

    fn devices(&self) -> &Self::Devices {
        &self.devices
    }

    fn conversations(&self) -> &Self::Conversations {
        &self.conversations
    }

    fn sync(&self) -> &Self::Sync {
        &self.sync
    }

    fn snapshots(&self) -> &Self::Snapshots {
        &self.snapshots
    }

    fn outbox(&self) -> &Self::Outbox {
        &self.outbox
    }
}

impl<E: EmailSender + 'static, K: SessionKicker + 'static> DeletionPorts for PgAuthPorts<E, K> {
    type Barrier = PgConversationRepository;
    type Counter = PgSyncRepository;
    fn deletion_barrier(&self) -> &Self::Barrier {
        &PgConversationRepository
    }
    fn deletion_counter(&self) -> &Self::Counter {
        &PgSyncRepository
    }
}
