//! The local part of a sign-out: it deletes the session's drafts and marks the session as
//! ended (ADR-061).

use crate::account::session::SessionIdentity;
use relay_domain::UserId;
use relay_storage::Store;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// Longest wait for the local part, so that a hanging disk can't block a sign-out.
pub(crate) const SIGN_OUT_LIMIT: Duration = Duration::from_secs(2);

/// Folder and key of the encrypted databases; memory only and never `Debug` (CE-020).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ChatConfig {
    pub(crate) data_dir: PathBuf,
    pub(crate) key: [u8; 32],
}

impl ChatConfig {
    pub(crate) fn database(&self, user_id: UserId) -> PathBuf {
        self.data_dir.join(format!("relay-{user_id}.db"))
    }
}

/// The chat configuration, shared with the account service. Its lock is held only to copy
/// or replace the value, so a sign-out can read it while a chat is being opened.
#[derive(Clone, Default)]
pub(crate) struct SharedConfig(Arc<std::sync::Mutex<Option<ChatConfig>>>);

impl SharedConfig {
    pub(crate) fn get(&self) -> Option<ChatConfig> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn set(&self, config: Option<ChatConfig>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = config;
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    BeforeCommit,
    Committed,
}

#[cfg(test)]
type StepHook = Arc<dyn Fn(Step) -> Result<(), relay_storage::StorageError> + Send + Sync>;

/// Reaches the drafts of the session that signs out, on a connection of its own. It must
/// never wait for the chat runtime: opening a chat holds that lock while it waits for the
/// session, which the sign-out already holds.
#[derive(Clone, Default)]
pub(crate) struct LocalDrafts {
    config: SharedConfig,
    /// Held while a database is opened, because recovery needs the files for itself. Its
    /// holder waits for nothing but the disk.
    opening: Arc<tokio::sync::Mutex<()>>,
    #[cfg(test)]
    hook: Option<StepHook>,
}

impl LocalDrafts {
    pub(crate) fn new(config: SharedConfig, opening: Arc<tokio::sync::Mutex<()>>) -> Self {
        Self {
            config,
            opening,
            #[cfg(test)]
            hook: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_hook(mut self, hook: StepHook) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Deletes the drafts of this session and marks it as ended, in one transaction. The
    /// sign-out goes on whatever happens here, and a failure is not reported.
    ///
    /// After [`SIGN_OUT_LIMIT`], or when the sign-out is dropped, the step is cancelled and
    /// changes nothing any more: the same session may be restored then and write a new
    /// draft. A commit that has begun can't be called back, but it still holds `opening`,
    /// so that session can't open its database, and can't save, before the commit is over.
    pub(crate) async fn end_session(&self, session: SessionIdentity) {
        let Some(config) = self.config.get() else {
            return;
        };
        let cancelled = CancellationToken::new();
        let _cancel_at_the_end = cancelled.clone().drop_guard();
        #[cfg(test)]
        let hook = self.hook.clone();
        let step = async {
            // Not on the blocking thread, where the limit could not end the wait.
            let exclusive = self.opening.clone().lock_owned().await;
            tokio::task::spawn_blocking(move || {
                // Given back on every way out, also after a failure or a panic.
                let _exclusive = exclusive;
                let path = config.database(session.user_id);
                // Without a database there are no drafts, and opening would create one.
                if cancelled.is_cancelled() || matches!(path.try_exists(), Ok(false)) {
                    return Ok(());
                }
                let mut store = Store::open(path, &config.key)?;
                let _committed = store.end_session(session.session_id, || {
                    #[cfg(test)]
                    if hook
                        .as_ref()
                        .is_some_and(|h| h(Step::BeforeCommit).is_err())
                    {
                        return false;
                    }
                    !cancelled.is_cancelled()
                })?;
                #[cfg(test)]
                if let (true, Some(hook)) = (_committed, &hook) {
                    hook(Step::Committed)?;
                }
                Ok::<_, relay_storage::StorageError>(())
            })
            .await
        };
        let _ = tokio::time::timeout(SIGN_OUT_LIMIT, step).await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        AccountService, ChatService, CoreError, EngineRuntime, NetworkAccountApi, NetworkChatApi,
        SessionEvent, StoredSession,
        chat_runtime::{
            ChatRuntime,
            support::{Fake, stored, within},
        },
    };
    use relay_domain::ConversationId;
    use relay_protocol::http::HttpErrorCode::{InvalidToken, Unauthorized};
    use relay_storage::{Draft, DraftSaved, StorageError};
    use std::{
        path::Path,
        sync::Mutex,
        task::{Context, Poll, Waker},
    };
    use tokio::sync::{mpsc, oneshot};

    const TEXT: &str = "half a sentence";
    pub(crate) const KEY: [u8; 32] = [7; 32];

    pub(crate) fn conversation() -> ConversationId {
        "00000000-0000-0000-0000-000000000010".parse().unwrap()
    }

    pub(crate) fn draft(session: &StoredSession, text: &str) -> Draft {
        Draft {
            conversation_id: conversation(),
            session_id: session.session_id,
            body: text.as_bytes().to_vec(),
            send_id: "00000000-0000-0000-0000-000000000020".parse().unwrap(),
        }
    }

    pub(crate) fn next_session() -> StoredSession {
        StoredSession {
            session_id: "00000000-0000-0000-0000-000000000004".parse().unwrap(),
            ..stored("next")
        }
    }

    pub(crate) fn api() -> NetworkChatApi {
        NetworkChatApi(relay_network::ApiClient::new("http://127.0.0.1:8080".into()).unwrap())
    }

    /// One start of the app: it hands over folder and key before it restores the session.
    pub(crate) struct App {
        pub(crate) fake: Fake,
        pub(crate) account: Arc<AccountService<Fake>>,
        pub(crate) chat: Arc<tokio::sync::Mutex<ChatRuntime<Fake>>>,
    }

    impl App {
        pub(crate) fn start(dir: &Path) -> Self {
            Self::start_hooked(dir, None)
        }

        pub(crate) fn start_hooked(dir: &Path, hook: Option<StepHook>) -> Self {
            let fake = Fake::default();
            let chat = ChatRuntime::default();
            let mut drafts = chat.local_drafts();
            if let Some(hook) = hook {
                drafts = drafts.with_hook(hook);
            }
            let account = AccountService::new(fake.clone()).with_local_drafts(drafts);
            let mut chat = chat;
            chat.configure(dir.to_path_buf(), KEY.to_vec()).unwrap();
            Self {
                fake,
                account: Arc::new(account),
                chat: Arc::new(tokio::sync::Mutex::new(chat)),
            }
        }

        /// Restores `session` without a server.
        pub(crate) async fn offline(dir: &Path, session: &StoredSession) -> Self {
            let app = Self::start(dir);
            app.fake.refresh_error(CoreError::Network);
            app.account.restore(session.clone()).await.unwrap();
            app
        }

        pub(crate) async fn open(&self) -> Arc<ChatService<NetworkChatApi, Fake>> {
            let mut chat = within("the chat lock", self.chat.lock()).await;
            within("opening", chat.get(self.account.clone(), api()))
                .await
                .unwrap()
        }

        async fn save(&self, draft: Draft) -> DraftSaved {
            let service = self.open().await;
            service
                .store
                .run(move |s| s.save_draft(&draft))
                .await
                .unwrap()
        }

        async fn text(&self, session: &StoredSession) -> Option<String> {
            let (chat, session) = (conversation(), session.session_id);
            let found = self
                .open()
                .await
                .store
                .run(move |s| s.draft(chat, session))
                .await
                .unwrap();
            found.map(|draft| String::from_utf8(draft.body).unwrap())
        }
    }

    /// The text that an app started offline on `dir` with `session` shows.
    async fn after_restart(dir: &Path, session: &StoredSession) -> Option<String> {
        App::offline(dir, session).await.text(session).await
    }

    /// The files as they are now, which is what a killed app leaves behind.
    pub(crate) fn killed(dir: &Path) -> tempfile::TempDir {
        let copy = tempfile::tempdir().unwrap();
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            // SQLite rebuilds the shared memory from the log.
            if !entry.file_name().to_string_lossy().ends_with("-shm") {
                std::fs::copy(entry.path(), copy.path().join(entry.file_name())).unwrap();
            }
        }
        copy
    }

    /// A folder in which `session` has saved `TEXT`, after the app was closed.
    async fn with_draft(session: &StoredSession) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let app = App::offline(dir.path(), session).await;
        assert_eq!(app.save(draft(session, TEXT)).await, DraftSaved::Stored);
        dir
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Way {
        ByTheUser,
        ThisDeviceRemoved,
        RenewalRefused,
        RequestRefused,
        RefusedAtStart,
        ClosedWith4002,
    }

    const EVERY_WAY: [Way; 6] = [
        Way::ByTheUser,
        Way::ThisDeviceRemoved,
        Way::RenewalRefused,
        Way::RequestRefused,
        Way::RefusedAtStart,
        Way::ClosedWith4002,
    ];

    async fn sign_out(app: &App, way: Way) {
        let account = &app.account;
        if way == Way::RefusedAtStart {
            app.fake.refresh_error(CoreError::Api(InvalidToken));
            assert!(account.restore(stored("first")).await.is_err());
            return;
        }
        account.restore(stored("first")).await.unwrap();
        let stamp = account.session_stamp().await.unwrap();
        match way {
            Way::ByTheUser => account.logout().await.unwrap(),
            Way::ThisDeviceRemoved => account
                .revoke_device(stamp.identity.device_id)
                .await
                .unwrap(),
            Way::RenewalRefused => {
                app.fake.refresh_error(CoreError::Api(InvalidToken));
                assert!(account.force_refresh(stamp).await.is_err());
            }
            Way::RequestRefused => {
                app.fake.device_errors([CoreError::Api(Unauthorized); 2]);
                assert!(account.list_devices().await.is_err());
            }
            Way::ClosedWith4002 => account.clear_if(stamp).await,
            Way::RefusedAtStart => {}
        }
    }

    /// What anyone could see at one moment of the sign-out, and the files at that moment.
    struct Seen {
        step: Step,
        signed_in: bool,
        reported: bool,
        server_told: bool,
        files: tempfile::TempDir,
    }

    /// No chat is opened before the sign-out, so folder and key can only come from the
    /// start of the app.
    #[tokio::test]
    async fn every_sign_out_removes_the_drafts_before_anyone_can_see_it() {
        for way in EVERY_WAY {
            let dir = with_draft(&stored("first")).await;
            let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
            let app_slot: Arc<Mutex<Option<App>>> = Arc::default();
            let hook: StepHook = {
                let (seen, slot, path) = (seen.clone(), app_slot.clone(), dir.path().to_path_buf());
                Arc::new(move |step| {
                    let slot = slot.lock().unwrap();
                    let app = slot.as_ref().unwrap();
                    let events = app.account.session_stream();
                    let restored = way != Way::RefusedAtStart;
                    seen.lock().unwrap().push(Seen {
                        step,
                        signed_in: app.account.session_snapshot().active().is_some(),
                        // Without a completed restore the first value is `SignedOut` too.
                        reported: restored && *events.borrow() == SessionEvent::SignedOut,
                        server_told: app.fake.calls().iter().any(|c| c.starts_with("revoke")),
                        files: killed(&path),
                    });
                    Ok(())
                })
            };
            let app = App::start_hooked(dir.path(), Some(hook));
            *app_slot.lock().unwrap() = Some(App {
                fake: app.fake.clone(),
                account: app.account.clone(),
                chat: app.chat.clone(),
            });
            within("the sign-out", sign_out(&app, way)).await;
            assert_eq!(app.account.whoami().await, Err(CoreError::NotSignedIn));
            app_slot.lock().unwrap().take();

            let seen = std::mem::take(&mut *seen.lock().unwrap());
            let steps: Vec<_> = seen.iter().map(|s| s.step).collect();
            assert_eq!(steps, [Step::BeforeCommit, Step::Committed], "{way:?}");
            for moment in seen {
                let step = moment.step;
                assert!(moment.signed_in && !moment.reported, "{way:?} {step:?}");
                // Removing this device is itself a request to the server.
                let told = way == Way::ThisDeviceRemoved;
                assert_eq!(moment.server_told, told, "{way:?} {step:?}");
                let kept = (step == Step::BeforeCommit).then(|| TEXT.to_owned());
                let found = after_restart(moment.files.path(), &stored("first")).await;
                assert_eq!(found, kept, "{way:?} {step:?}");
            }
            // The credentials could not be deleted, or the app was killed before that.
            let found = after_restart(dir.path(), &stored("first")).await;
            assert_eq!(found, None, "{way:?}");
        }
    }

    #[tokio::test]
    async fn a_save_that_waited_for_the_disk_writes_nothing_after_the_sign_out() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        let app = App::start(dir.path());
        app.account.restore(session.clone()).await.unwrap();
        let store = app.open().await.store.clone();
        let (entered_tx, entered) = oneshot::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let late = draft(&session, "late");
        let save = tokio::spawn(async move {
            store
                .run(move |s| {
                    entered_tx.send(()).unwrap();
                    released.recv().unwrap();
                    s.save_draft(&late)
                })
                .await
        });
        within("the save", entered).await.unwrap();
        within("the sign-out", app.account.logout()).await.unwrap();
        release.send(()).unwrap();
        let saved = within("the late save", save).await.unwrap();
        assert_eq!(saved, Ok(DraftSaved::SessionEnded));
        let files = killed(dir.path());
        assert_eq!(after_restart(files.path(), &session).await, None);
    }

    #[tokio::test]
    async fn the_same_session_can_keep_new_text_after_an_interrupted_sign_out() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        sign_out(&App::start(dir.path()), Way::ByTheUser).await;
        let app = App::offline(dir.path(), &session).await;
        assert_eq!(app.text(&session).await, None);
        assert_eq!(app.save(draft(&session, "new")).await, DraftSaved::Stored);
        drop(app);
        let found = after_restart(dir.path(), &session).await;
        assert_eq!(found.as_deref(), Some("new"));
    }

    #[tokio::test]
    async fn the_next_session_keeps_its_own_drafts_and_never_sees_older_ones() {
        let (first, second) = (stored("first"), next_session());
        for signed_out in [true, false] {
            // Without a sign-out: the credentials were lost, so there is no mark.
            let dir = with_draft(&first).await;
            if signed_out {
                sign_out(&App::start(dir.path()), Way::ByTheUser).await;
            }
            let app = App::offline(dir.path(), &second).await;
            assert_eq!(app.text(&second).await, None);
            assert_eq!(app.save(draft(&second, "second")).await, DraftSaved::Stored);
            drop(app);
            let app = App::offline(dir.path(), &second).await;
            assert_eq!(app.text(&second).await.as_deref(), Some("second"));
            assert_eq!(app.text(&first).await, None);
        }
        // Deleted, not only hidden: even the first session finds nothing any more.
        let dir = with_draft(&first).await;
        App::offline(dir.path(), &second).await.open().await;
        assert_eq!(after_restart(dir.path(), &first).await, None);
        // Another user has another database.
        let dir = with_draft(&first).await;
        let other = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000091".parse().unwrap(),
            ..next_session()
        };
        assert_eq!(after_restart(dir.path(), &other).await, None);
    }

    #[tokio::test]
    async fn a_sign_out_whose_step_fails_still_completes() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        let failing: StepHook = Arc::new(|_| Err(StorageError::Database));
        let app = App::start_hooked(dir.path(), Some(failing));
        within("the sign-out", sign_out(&app, Way::ByTheUser)).await;
        assert_eq!(app.account.whoami().await, Err(CoreError::NotSignedIn));
        assert!(app.fake.calls().iter().any(|c| c.starts_with("revoke")));
        // The next sign-in does not show the text.
        assert_eq!(after_restart(dir.path(), &next_session()).await, None);

        // The same with a file that can't be opened at all.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("relay-{}.db", session.user_id));
        std::fs::write(&file, vec![1; 8192]).unwrap();
        let app = App::start(dir.path());
        within("the sign-out", sign_out(&app, Way::ByTheUser)).await;
        assert_eq!(app.account.whoami().await, Err(CoreError::NotSignedIn));
        assert_eq!(std::fs::read(file).unwrap(), vec![1; 8192]);
    }

    #[tokio::test]
    async fn a_sign_out_creates_no_database() {
        let dir = tempfile::tempdir().unwrap();
        sign_out(&App::start(dir.path()), Way::ByTheUser).await;
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// A step that reports where it is and waits before its commit, like a hanging disk.
    pub(crate) fn gated() -> (
        StepHook,
        mpsc::UnboundedReceiver<Step>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (steps_tx, steps) = mpsc::unbounded_channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let released = Mutex::new(released);
        let hook: StepHook = Arc::new(move |step| {
            steps_tx.send(step).unwrap();
            if step == Step::BeforeCommit {
                released.lock().unwrap().recv().unwrap();
            }
            Ok(())
        });
        (hook, steps, release)
    }

    async fn opening_lock(app: &App) -> Arc<tokio::sync::Mutex<()>> {
        app.chat.lock().await.local_drafts().opening
    }

    pub(crate) fn is_waiting(future: std::pin::Pin<&mut impl Future>) -> bool {
        let mut context = Context::from_waker(Waker::noop());
        future.poll(&mut context).is_pending()
    }

    /// Signs out while the step can't finish, until the limit has passed.
    async fn sign_out_past_the_limit(app: &App) {
        tokio::time::pause();
        let mut leaving = Box::pin(app.account.logout());
        assert!(is_waiting(leaving.as_mut()));
        tokio::time::advance(SIGN_OUT_LIMIT + Duration::from_millis(1)).await;
        tokio::time::resume();
        within("the sign-out", leaving).await.unwrap();
        assert_eq!(app.account.whoami().await, Err(CoreError::NotSignedIn));
    }

    /// `session` signs in on the running app and keeps what it writes.
    async fn keeps_new_text(app: App, dir: &Path, session: &StoredSession) {
        app.account.restore(session.clone()).await.unwrap();
        assert_eq!(app.save(draft(session, "new")).await, DraftSaved::Stored);
        drop(app);
        let found = after_restart(dir, session).await;
        assert_eq!(found.as_deref(), Some("new"));
    }

    #[tokio::test]
    async fn a_hanging_disk_delays_the_sign_out_only_up_to_the_limit() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        let (hanging, mut entered, release) = gated();
        let app = App::start_hooked(dir.path(), Some(hanging));
        app.account.restore(session.clone()).await.unwrap();
        tokio::time::pause();
        let account = app.account.clone();
        let leaving = tokio::spawn(async move { account.logout().await });
        // Time stands still while the step runs, so this can only run out without a step.
        let started = within("the step", entered.recv()).await;
        assert_eq!(started, Some(Step::BeforeCommit));
        let almost = SIGN_OUT_LIMIT - Duration::from_millis(1);
        tokio::time::advance(almost).await;
        assert!(!leaving.is_finished());
        assert!(app.account.session_snapshot().active().is_some());
        tokio::time::advance(Duration::from_millis(2)).await;
        tokio::time::resume();
        within("the sign-out", leaving).await.unwrap().unwrap();
        assert_eq!(app.account.whoami().await, Err(CoreError::NotSignedIn));
        release.send(()).unwrap();
    }

    /// The step holds the lock that every open needs, so the next session waits for it and
    /// can't save before it is over.
    #[tokio::test]
    async fn a_step_that_outlives_its_sign_out_changes_nothing() {
        let session = stored("first");
        let other_user = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000091".parse().unwrap(),
            ..next_session()
        };
        for (dropped, next) in [
            (false, &session),
            (true, &session),
            (false, &other_user),
            (true, &other_user),
        ] {
            let dir = with_draft(&session).await;
            let (hook, mut steps, release) = gated();
            let app = App::start_hooked(dir.path(), Some(hook));
            app.account.restore(session.clone()).await.unwrap();
            tokio::time::pause();
            {
                let mut leaving = Box::pin(app.account.logout());
                assert!(is_waiting(leaving.as_mut()));
                let started = within("the step", steps.recv()).await;
                assert_eq!(started, Some(Step::BeforeCommit));
                if !dropped {
                    tokio::time::advance(SIGN_OUT_LIMIT + Duration::from_millis(1)).await;
                    within("the sign-out", leaving).await.unwrap();
                }
            }
            tokio::time::resume();
            app.account.restore(next.clone()).await.unwrap();
            assert!(opening_lock(&app).await.try_lock().is_err());
            {
                let mut opening = Box::pin(app.open());
                assert!(is_waiting(opening.as_mut()));
                release.send(()).unwrap();
                within("the opening", opening).await;
            }
            assert!(steps.try_recv().is_err(), "committed, dropped: {dropped}");
            keeps_new_text(app, dir.path(), next).await;
            if next.user_id != session.user_id {
                let found = after_restart(dir.path(), &session).await;
                assert_eq!(found.as_deref(), Some(TEXT));
            }
        }
    }

    #[test]
    fn a_step_that_has_not_started_by_the_limit_never_starts() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let session = stored("first");
            let dir = with_draft(&session).await;
            let (hook, mut steps, release) = gated();
            release.send(()).unwrap();
            let app = App::start_hooked(dir.path(), Some(hook));
            app.account.restore(session.clone()).await.unwrap();
            let (free, occupied) = std::sync::mpsc::channel::<()>();
            let busy = tokio::task::spawn_blocking(move || occupied.recv());
            sign_out_past_the_limit(&app).await;
            free.send(()).unwrap();
            within("the only thread", busy).await.unwrap().unwrap();
            keeps_new_text(app, dir.path(), &session).await;
            assert!(steps.try_recv().is_err());
        });
    }

    #[tokio::test]
    async fn a_step_that_waits_for_the_lock_gives_up_at_the_limit() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        let (hook, mut steps, release) = gated();
        release.send(()).unwrap();
        let app = App::start_hooked(dir.path(), Some(hook));
        app.account.restore(session.clone()).await.unwrap();
        let opening = opening_lock(&app).await;
        let held = opening.clone().lock_owned().await;
        let users = Arc::strong_count(&opening);
        sign_out_past_the_limit(&app).await;
        // Whoever still waited, or was about to, would hold a reference of its own.
        assert_eq!(Arc::strong_count(&opening), users);
        drop(held);
        assert!(opening.try_lock().is_ok());
        keeps_new_text(app, dir.path(), &session).await;
        assert!(steps.try_recv().is_err());
    }

    #[tokio::test]
    async fn the_lock_is_given_back_however_the_step_ends() {
        let ways: [StepHook; 3] = [
            Arc::new(|_| Ok(())),
            Arc::new(|_| Err(StorageError::Database)),
            Arc::new(|_| panic!("the step panics")),
        ];
        for hook in ways {
            let session = stored("first");
            let dir = with_draft(&session).await;
            let app = App::start_hooked(dir.path(), Some(hook));
            sign_out(&app, Way::ByTheUser).await;
            assert!(opening_lock(&app).await.try_lock().is_ok());
            keeps_new_text(app, dir.path(), &session).await;
        }
    }

    /// Opening a chat holds the chat lock and waits for the session, which the refused
    /// restore holds. The sign-out must reach the drafts all the same.
    #[tokio::test]
    async fn a_chat_that_waits_for_the_session_does_not_stop_the_sign_out() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        let (steps_tx, mut steps) = mpsc::unbounded_channel();
        let hook: StepHook = Arc::new(move |step| {
            steps_tx.send(step).unwrap();
            Ok(())
        });
        let app = App::start_hooked(dir.path(), Some(hook));
        app.fake.refresh_error(CoreError::Api(InvalidToken));
        let (mut asked, answer) = app.fake.gate_refresh();
        let (account, credentials) = (app.account.clone(), session.clone());
        let restore = tokio::spawn(async move { account.restore(credentials).await });
        within("the refresh", asked.recv()).await.unwrap();
        let (account, chat) = (app.account.clone(), app.chat.clone());
        let mut opening = Box::pin(async move { chat.lock().await.get(account, api()).await });
        let mut context = Context::from_waker(Waker::noop());
        assert!(opening.as_mut().poll(&mut context).is_pending());
        assert!(app.chat.try_lock().is_err());

        answer.send(()).unwrap();
        // `opening` keeps the chat lock and is not polled until the step is written.
        for step in [Step::BeforeCommit, Step::Committed] {
            assert_eq!(within("the step", steps.recv()).await, Some(step));
        }
        assert!(within("the restore", restore).await.unwrap().is_err());
        let opened = within("the opening", opening).await;
        assert!(matches!(opened, Err(CoreError::NotSignedIn)));
        assert_eq!(after_restart(dir.path(), &session).await, None);
    }

    /// The other order: the step is written, the session is still there, and a chat opens.
    #[tokio::test]
    async fn a_chat_opened_during_the_sign_out_does_not_remove_its_mark() {
        let session = stored("first");
        let dir = with_draft(&session).await;
        let (steps_tx, mut steps) = mpsc::unbounded_channel();
        let hook: StepHook = Arc::new(move |step| {
            steps_tx.send(step).unwrap();
            Ok(())
        });
        let app = App::start_hooked(dir.path(), Some(hook));
        app.account.restore(session.clone()).await.unwrap();
        let mut leaving = Box::pin(app.account.logout());
        let mut context = Context::from_waker(Waker::noop());
        assert!(leaving.as_mut().poll(&mut context).is_pending());
        for step in [Step::BeforeCommit, Step::Committed] {
            assert_eq!(within("the step", steps.recv()).await, Some(step));
        }
        // `leaving` is not polled here, so the session has not ended in memory yet.
        assert!(app.account.session_snapshot().active().is_some());
        let saved = app.save(draft(&session, "late")).await;
        assert_eq!(saved, DraftSaved::SessionEnded);
        within("the sign-out", leaving).await.unwrap();
        assert_eq!(after_restart(dir.path(), &session).await, None);
    }

    #[tokio::test]
    async fn a_dropped_sign_out_still_ends_the_session() {
        let dir = with_draft(&stored("first")).await;
        let app = App::start(dir.path());
        app.account.restore(stored("first")).await.unwrap();
        let events = app.account.session_stream();
        {
            let mut leaving = Box::pin(app.account.logout());
            let mut context = Context::from_waker(Waker::noop());
            assert!(matches!(leaving.as_mut().poll(&mut context), Poll::Pending));
        }
        assert_eq!(app.account.whoami().await, Err(CoreError::NotSignedIn));
        assert_eq!(*events.borrow(), SessionEvent::SignedOut);
    }

    /// The real engine without a server: port 9 refuses the connection.
    pub(crate) fn engine() -> Arc<EngineRuntime> {
        EngineRuntime::start_isolated(engine_config()).unwrap()
    }

    pub(crate) fn engine_config() -> crate::EngineConfig {
        crate::EngineConfig {
            server_url: "http://127.0.0.1:9".into(),
            platform: "android".into(),
            device_name: None,
        }
    }

    pub(crate) fn on_engine<T: Send + 'static>(
        engine: &Arc<EngineRuntime>,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        let (done, result) = std::sync::mpsc::channel();
        engine.spawn(async move {
            let _ = done.send(work.await);
        });
        result.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    pub(crate) async fn engine_store(
        engine: &EngineRuntime,
        dir: PathBuf,
    ) -> Arc<ChatService<NetworkChatApi, NetworkAccountApi>> {
        engine.chat_configure(dir, KEY.to_vec()).await.unwrap();
        let account = engine.account().unwrap();
        account.restore(stored("first")).await.unwrap();
        engine.chat().await.unwrap()
    }

    /// Stopping the engine forgets the session in memory like a sign-out, but it is none:
    /// the same session is restored at the next start.
    #[test]
    fn stopping_the_engine_keeps_the_draft_and_signing_out_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let session = stored("first").session_id;
        for (sign_out, expected) in [(false, None), (true, Some(TEXT)), (false, None)] {
            let engine = engine();
            let (runner, path) = (engine.clone(), dir.path().to_path_buf());
            let found = on_engine(&engine, async move {
                let service = engine_store(&runner, path).await;
                let found = service
                    .store
                    .run(move |s| {
                        let found = s.draft(conversation(), session)?;
                        assert_eq!(
                            s.save_draft(&draft(&stored("first"), TEXT))?,
                            DraftSaved::Stored
                        );
                        Ok(found)
                    })
                    .await
                    .unwrap();
                if sign_out {
                    let left = runner.account().unwrap().logout().await;
                    assert_eq!(left, Err(CoreError::Network));
                }
                found.map(|draft| String::from_utf8(draft.body).unwrap())
            });
            engine.shutdown().unwrap();
            assert_eq!(found.as_deref(), expected);
        }
    }

    /// As without the step: an open that waits for the disk is aborted at the drain limit.
    #[test]
    fn a_hanging_step_does_not_hold_up_the_engine_stop() {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine();
        let (runner, path) = (engine.clone(), dir.path().to_path_buf());
        let held = on_engine(&engine, async move {
            runner.chat_configure(path, KEY.to_vec()).await.unwrap();
            let account = runner.account().unwrap();
            account.restore(stored("first")).await.unwrap();
            let drafts = runner.chat.lock().await.local_drafts();
            drafts.opening.lock_owned().await
        });
        let (runner, chat) = (engine.clone(), engine.chat.clone());
        let opening = engine.spawn(async move { runner.chat().await.map(|_| ()) });
        while chat.try_lock().is_ok() {
            std::thread::yield_now();
        }
        engine.shutdown_with_timeout(Duration::ZERO).unwrap();
        assert!(opening.is_finished());
        assert_eq!(engine.state(), Ok(crate::EngineState::Stopped));
        drop(held);
    }
}
