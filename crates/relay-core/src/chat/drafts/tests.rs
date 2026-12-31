//! A chat's unsent text through its one owner (ADR-061).

use super::{owner::new_send_id, *};
use crate::{
    AccountService, CoreError, EngineRuntime, NetworkAccountApi, NetworkChatApi, StoredSession,
    chat::{
        local_drafts::tests::{
            App, KEY, conversation, engine, engine_config, engine_store, gated, is_waiting, killed,
            next_session, on_engine,
        },
        store::StorePoint,
    },
    chat_runtime::support::{Fake, stored, within},
};
use relay_domain::{EventSeq, SequenceNumber};
use relay_storage::{
    ConfirmedMessage, ConversationOverview, ConversationRow, Draft, DraftSaved, PendingSend,
    PendingStatus, ReportedCursors, Snapshot, Store,
};
use std::{path::Path, sync::Arc};
use tokio::sync::{broadcast, mpsc};

type Service<B = Fake> = Arc<ChatService<NetworkChatApi, B>>;

/// Runs one test. A deadlock must fail it quickly: a dropped runtime would wait for ever for
/// a store thread that hangs, so that one is left behind instead.
fn limited(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let limit = std::time::Duration::from_secs(30);
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(async {
            let done = tokio::time::timeout(limit, test).await;
            assert!(done.is_ok(), "the test hangs");
        });
    }));
    runtime.shutdown_background();
    if let Err(panic) = done {
        std::panic::resume_unwind(panic);
    }
}

const SAVED: Result<DraftSaveOutcome, CoreError> = Ok(DraftSaveOutcome::Saved);

fn refused_save(why: DraftRefused) -> Result<DraftSaveOutcome, CoreError> {
    Ok(DraftSaveOutcome::Refused(why))
}

fn refused_send(why: DraftRefused) -> Result<DraftSendOutcome, CoreError> {
    Ok(DraftSendOutcome::Refused(why))
}

fn other_chat() -> ConversationId {
    "00000000-0000-0000-0000-000000000012".parse().unwrap()
}

/// The message box of one chat: the owner on the app side.
struct Side<B: AccountApi = Fake> {
    service: Service<B>,
    chat: ConversationId,
    ticket: DraftTicket,
    text: String,
    send_id: ClientMessageId,
}

impl<B: AccountApi> Side<B> {
    async fn open_chat(service: &Service<B>, chat: ConversationId) -> Self {
        let opened = within("the open", service.open_draft(chat)).await.unwrap();
        Self {
            service: service.clone(),
            chat,
            ticket: opened.ticket,
            text: opened.text,
            send_id: opened.send_id,
        }
    }

    async fn open(service: &Service<B>) -> Self {
        Self::open_chat(service, conversation()).await
    }

    /// Owns what it needs, so it can outlive this side or be dropped halfway.
    fn saving(
        &self,
        text: &str,
    ) -> impl Future<Output = Result<DraftSaveOutcome, CoreError>> + Send + use<B> {
        let (service, chat, ticket) = (self.service.clone(), self.chat, self.ticket);
        let text = text.to_owned();
        async move { service.save_draft(chat, ticket, text, false).await }
    }

    fn sending(
        &self,
        id: ClientMessageId,
        text: &str,
    ) -> impl Future<Output = Result<DraftSendOutcome, CoreError>> + Send + use<B> {
        let (service, chat, ticket) = (self.service.clone(), self.chat, self.ticket);
        let text = text.to_owned();
        async move { service.send_draft(chat, ticket, id, text).await }
    }

    async fn save(&self, text: &str) -> Result<DraftSaveOutcome, CoreError> {
        within("the save", self.saving(text)).await
    }

    async fn send(&self, id: ClientMessageId, text: &str) -> DraftSendOutcome {
        within("the send", self.sending(id, text)).await.unwrap()
    }

    /// Sends and expects success; returns the next id and whether a draft was kept.
    async fn sent(&self, id: ClientMessageId, text: &str) -> (ClientMessageId, bool) {
        match self.send(id, text).await {
            DraftSendOutcome::Sent {
                next_id,
                draft_kept,
            } => (next_id, draft_kept),
            other => panic!("not sent: {other:?}"),
        }
    }
}

/// An app that is signed in offline, with both chats known.
async fn app(dir: &Path) -> (App, Service) {
    let app = App::offline(dir, &stored("first")).await;
    let service = app.open().await;
    add_chats(&service).await;
    (app, service)
}

/// Lets the signed-in user know both chats.
async fn add_chats(service: &Service) {
    let known = |id| ConversationRow {
        peer_deleted: false,
        id,
        peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
        peer_handle: "bob".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-12-26T00:00:00Z".into(),
        reported: ReportedCursors::default(),
        created_at: None,
        contact_state: None,
    };
    let chats = [known(conversation()), known(other_chat())];
    let added = service.store.run(move |s| {
        for chat in &chats {
            s.upsert_conversation(chat)?;
        }
        Ok(())
    });
    added.await.unwrap();
}

/// The stored draft of the first chat: its text and its id.
async fn draft<B: AccountApi>(service: &Service<B>) -> Option<(String, ClientMessageId)> {
    let session = stored("").session_id;
    let found = service
        .store
        .run(move |s| s.draft(conversation(), session))
        .await
        .unwrap();
    found.map(|d| (String::from_utf8(d.body).unwrap(), d.send_id))
}

async fn draft_text<B: AccountApi>(service: &Service<B>) -> Option<String> {
    draft(service).await.map(|(text, _)| text)
}

/// The queued messages: text and id.
async fn queued<B: AccountApi>(service: &Service<B>) -> Vec<(String, ClientMessageId)> {
    let rows = service.pending().await.unwrap();
    let text = |row: PendingSend| String::from_utf8(row.body).unwrap();
    rows.into_iter()
        .map(|row| (row.client_message_id, row))
        .map(|(id, row)| (text(row), id))
        .collect()
}

/// The server's answer to every queued message.
fn confirm_all(store: &mut Store) -> Result<(), StorageError> {
    let own = stored("").user_id;
    for sent in store.list_in_creation_order()? {
        let n = store.cursor()?.0 + 1;
        let message = ConfirmedMessage {
            id: format!("00000000-0000-0000-0001-{n:012}").parse().unwrap(),
            conversation_id: sent.conversation_id,
            sender_id: own,
            client_message_id: sent.client_message_id,
            sequence_number: SequenceNumber(n),
            body: sent.body,
            created_at: "2026-12-26T00:00:01Z".into(),
            parked: false,
        };
        store.apply_batch(&[message], EventSeq(n), own)?;
    }
    Ok(())
}

async fn confirmed<B: AccountApi>(service: &Service<B>) -> Vec<ClientMessageId> {
    let page = service.store.run(|s| s.page(conversation(), None, 100));
    let page = page.await.unwrap();
    page.into_iter().map(|m| m.client_message_id).collect()
}

/// From now on every `point` fails.
fn fail_at(service: &Service, points: &'static [StorePoint]) {
    service.store.hooks.set(move |point, _| {
        if points.contains(&point) {
            Err(StorageError::Database)
        } else {
            Ok(())
        }
    });
}

/// A disk that hangs: the next write reports itself and waits for the release.
fn hang(
    service: &Service<impl AccountApi>,
) -> (mpsc::UnboundedReceiver<()>, std::sync::mpsc::Sender<()>) {
    let (entered_tx, entered) = mpsc::unbounded_channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let once = std::sync::Mutex::new(Some(released));
    service.store.hooks.set(move |point, _| {
        let held = (point == StorePoint::BeforeWrite).then(|| once.lock().unwrap().take());
        if let Some(Some(released)) = held {
            entered_tx.send(()).unwrap();
            let _ = released.recv();
        }
        Ok(())
    });
    (entered, release)
}

// --- One owner ------------------------------------------------------------------------

#[test]
fn text_survives_a_restart_and_a_new_token_exactly_as_typed() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let typed = "  half a 👨‍👩‍👧‍👦 sentence \n مرحبا\t ";
        let (first, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.text, "");
        assert_eq!(side.save(typed).await, SAVED);
        drop((first, service, side));

        // Offline, then online, where the restore renews the token.
        for online in [false, true] {
            let app = App::start(dir.path());
            if !online {
                app.fake.refresh_error(CoreError::Network);
            }
            app.account.restore(stored("first")).await.unwrap();
            let side = Side::open(&app.open().await).await;
            assert_eq!(side.text, typed);
            let stamp = app.account.session_stamp().await.unwrap();
            app.account.force_refresh(stamp).await.unwrap();
            assert_eq!(side.save(typed).await, SAVED);
            assert_eq!(draft_text(&app.open().await).await.as_deref(), Some(typed));
        }
    });
}

#[test]
fn only_the_newest_owner_can_save_and_send() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let old = Side::open(&service).await;
        assert_eq!(old.save("old").await, SAVED);
        let new = Side::open(&service).await;
        assert_eq!((new.text.as_str(), new.send_id), ("old", old.send_id));

        let replaced = DraftRefused::Replaced;
        assert_eq!(old.save("late").await, refused_save(replaced));
        assert_eq!(old.save("").await, refused_save(replaced));
        let sent = old.sending(old.send_id, "late").await;
        assert_eq!(sent, refused_send(replaced));
        assert_eq!(draft_text(&service).await.as_deref(), Some("old"));
        assert_eq!(new.save("new").await, SAVED);
        assert_eq!(draft_text(&service).await.as_deref(), Some("new"));
        assert!(queued(&service).await.is_empty());

        // A ticket is good for its own chat only.
        let ticket = new.ticket;
        let save = |chat| service.save_draft(chat, ticket, "x".into(), false);
        let not_open = refused_save(DraftRefused::NotOpen);
        assert_eq!(save(other_chat()).await, not_open);
        let other = Side::open_chat(&service, other_chat()).await;
        assert_eq!(save(other_chat()).await, refused_save(replaced));
        // Another chat's owner does not replace this one.
        assert_eq!(other.save("other").await, SAVED);
        assert_eq!(new.save("newer").await, SAVED);
    });
}

#[test]
fn an_open_waits_for_a_hanging_save_and_shows_its_text() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let old = Side::open(&service).await;
        let (mut entered, release) = hang(&service);
        let save = tokio::spawn(old.saving("slow"));
        within("the save", entered.recv()).await.unwrap();
        let mut opening = Box::pin(service.open_draft(conversation()));
        assert!(is_waiting(opening.as_mut()));
        let mut late = Box::pin(old.saving("late"));
        assert!(is_waiting(late.as_mut()));
        release.send(()).unwrap();
        assert_eq!(within("the save", save).await.unwrap(), SAVED);
        let opened = within("the open", opening).await.unwrap();
        assert_eq!(opened.text, "slow");
        let late = within("the late save", late).await;
        assert_eq!(late, refused_save(DraftRefused::Replaced));
        assert_eq!(draft_text(&service).await.as_deref(), Some("slow"));
    });
}

#[test]
fn an_open_waits_for_a_hanging_send_and_shows_an_empty_box() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let old = Side::open(&service).await;
        assert_eq!(old.save("hello").await, SAVED);
        let (mut entered, release) = hang(&service);
        let send = tokio::spawn(old.sending(old.send_id, "hello"));
        within("the send", entered.recv()).await.unwrap();
        let mut opening = Box::pin(service.open_draft(conversation()));
        assert!(is_waiting(opening.as_mut()));
        release.send(()).unwrap();
        let sent = within("the send", send).await.unwrap().unwrap();
        assert!(matches!(sent, DraftSendOutcome::Sent { .. }));
        let opened = within("the open", opening).await.unwrap();
        assert_eq!(opened.text, "");
        assert_ne!(opened.send_id, old.send_id);
        assert_eq!(queued(&service).await, [("hello".into(), old.send_id)]);
        assert_eq!(draft(&service).await, None);
    });
}

/// A caller that is gone does not let the next command overtake: here the save already
/// works on the store, and its future is dropped.
#[test]
fn a_command_without_a_caller_still_finishes_before_the_next() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let old = Side::open(&service).await;
        let (mut entered, release) = hang(&service);
        {
            let mut save = Box::pin(old.saving("slow"));
            assert!(is_waiting(save.as_mut()));
            within("the save", entered.recv()).await.unwrap();
        }
        let drafts = service.drafts.as_ref().unwrap();
        assert!(drafts.state.try_lock().is_err());
        let mut opening = Box::pin(service.open_draft(conversation()));
        assert!(is_waiting(opening.as_mut()));
        release.send(()).unwrap();
        assert_eq!(within("the open", opening).await.unwrap().text, "slow");
    });
}

#[test]
fn commands_run_in_the_order_of_their_arrival() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let first = Side::open(&service).await;
        let second = Side::open_chat(&service, other_chat()).await;
        let session = stored("").session_id;
        let order: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let seen = order.clone();
        // Reads back what each write has just stored in one of the chats.
        let texts = std::sync::Mutex::new([None, None]);
        service.store.hooks.set(move |point, store| {
            if point == StorePoint::AfterWrite {
                let mut texts = texts.lock().unwrap();
                for (last, chat) in texts.iter_mut().zip([conversation(), other_chat()]) {
                    let now = store.draft(chat, session)?.map(|d| d.body);
                    if *last != now {
                        let text = now.clone().unwrap_or_default();
                        seen.lock().unwrap().push(String::from_utf8(text).unwrap());
                        *last = now;
                    }
                }
            }
            Ok(())
        });
        let lock = service.drafts.as_ref().unwrap().state.clone();
        let held = lock.lock_owned().await;
        let mut commands = Vec::new();
        for n in 0..20 {
            let side = if n % 3 == 0 { &second } else { &first };
            let mut save = Box::pin(side.saving(&n.to_string()));
            assert!(is_waiting(save.as_mut()));
            commands.push(save);
        }
        // Draft commands that wait hold up nothing else.
        let direct = service.send(other_chat(), "direct".into());
        within("the direct send", direct).await.unwrap();
        assert_eq!(queued(&service).await.len(), 1);
        drop(held);
        // The newest is asked for first, which must not matter.
        let mut running = tokio::task::JoinSet::new();
        for save in commands.into_iter().rev() {
            running.spawn(save);
        }
        while let Some(saved) = within("the saves", running.join_next()).await {
            assert_eq!(saved.unwrap(), SAVED);
        }
        let expected: Vec<_> = (0..20).map(|n| n.to_string()).collect();
        assert_eq!(*order.lock().unwrap(), expected);
    });
}

#[test]
fn blank_text_removes_the_draft_and_too_long_text_leaves_it() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        for blank in ["", " \n\t ", "\u{feff}\u{a0}"] {
            assert_eq!(side.save("text").await, SAVED);
            assert_eq!(side.save(blank).await, SAVED);
            assert_eq!(draft(&service).await, None);
        }
        assert_eq!(side.save("text").await, SAVED);
        let too_long = "x".repeat(relay_storage::DRAFT_MAX_BYTES + 1);
        assert_eq!(side.save(&too_long).await, Ok(DraftSaveOutcome::TooLong));
        assert_eq!(draft(&service).await, Some(("text".into(), side.send_id)));
        // The user shortens it and sends at once: made from the version still stored.
        let (_, kept) = side.sent(side.send_id, "short").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
    });
}

// --- Sending --------------------------------------------------------------------------

#[test]
fn a_send_removes_the_draft_and_names_a_new_id() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("ok").await, SAVED);
        let (second, kept) = side.sent(side.send_id, "ok").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        // The same words again are another message.
        assert_eq!(side.save("ok").await, SAVED);
        assert_eq!(draft(&service).await, Some(("ok".into(), second)));
        let (third, kept) = side.sent(second, "ok").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        assert_ne!(side.send_id, second);
        assert_ne!(second, third);
        let both = [("ok".into(), side.send_id), ("ok".into(), second)];
        assert_eq!(queued(&service).await, both);
    });
}

/// The app is killed after every page that the send wrote to the log.
#[test]
fn a_send_killed_at_any_moment_is_a_draft_or_a_message() {
    limited(async {
        const LOG_HEADER: u64 = 32;
        const LOG_PAGE: u64 = 24 + 4096;
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        let text = "hello ".repeat(1_000);
        assert_eq!(side.save(&text).await, SAVED);
        let name = format!("relay-{}.db", stored("").user_id);
        let log = |dir: &Path| dir.join(format!("{name}-wal"));
        let pages = || (log(dir.path()).metadata().unwrap().len() - LOG_HEADER) / LOG_PAGE;
        let before = pages();
        let (_, kept) = side.sent(side.send_id, &text).await;
        assert!(!kept && pages() > before);
        let (mut drafts, mut messages) = (0, 0);
        for page in before..=pages() {
            let copy = killed(dir.path());
            let file = std::fs::File::options().write(true).open(log(copy.path()));
            file.unwrap().set_len(LOG_HEADER + page * LOG_PAGE).unwrap();
            let mut store = Store::open(copy.path().join(&name), &KEY).unwrap();
            let session = stored("").session_id;
            store.begin_session(session).unwrap();
            let draft = store.draft(conversation(), session).unwrap();
            let queued = store.list_in_creation_order().unwrap();
            assert_ne!(draft.is_some(), !queued.is_empty(), "page {page}");
            drafts += u32::from(draft.is_some());
            messages += u32::from(!queued.is_empty());
        }
        assert!(drafts > 0 && messages > 0, "{drafts}, {messages}");
    });
}

#[test]
fn typing_on_after_the_last_save_and_sending_at_once_leaves_no_draft() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("hel").await, SAVED);
        let (next, kept) = side.sent(side.send_id, "hello").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        // Also for the text that this owner found when it opened.
        assert_eq!(side.save("half").await, SAVED);
        let side = Side::open(&service).await;
        assert_eq!(side.send_id, next);
        let (_, kept) = side.sent(next, "half a sentence").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        // And without any save.
        let side = Side::open(&service).await;
        let (_, kept) = side.sent(side.send_id, "never saved").await;
        assert!(!kept);
        let texts: Vec<_> = queued(&service).await.into_iter().map(|m| m.0).collect();
        assert_eq!(texts, ["hello", "half a sentence", "never saved"]);
    });
}

#[test]
fn a_send_after_a_failed_save_leaves_no_draft() {
    limited(async {
        // The save fails before or after its write, so the old or the new text is stored.
        for (point, stored) in [
            (StorePoint::BeforeWrite, "old"),
            (StorePoint::AfterWrite, "new"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (_app, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            assert_eq!(side.save("old").await, SAVED);
            service.store.hooks.set(move |at, _| {
                if at == point {
                    Err(StorageError::Database)
                } else {
                    Ok(())
                }
            });
            assert_eq!(side.save("new").await, Err(CoreError::Storage));
            service.store.hooks.set(|_, _| Ok(()));
            assert_eq!(draft_text(&service).await.as_deref(), Some(stored));
            let (_, kept) = side.sent(side.send_id, "newer").await;
            assert!(!kept);
            assert_eq!(draft(&service).await, None);
            assert_eq!(queued(&service).await, [("newer".into(), side.send_id)]);
        }
    });
}

#[test]
fn the_engine_trims_once_and_checks_the_trimmed_text() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        let typed = "\u{feff} \u{a0}hi  there\n\n ";
        assert_eq!(side.save(typed).await, SAVED);
        assert_eq!(draft_text(&service).await.as_deref(), Some(typed));
        for blank in ["", " \n", "\u{feff}"] {
            let sent = side.sending(side.send_id, blank).await;
            assert_eq!(sent, Err(CoreError::InvalidInput));
        }
        let long = format!("  {}  ", "x".repeat(MAX_BODY_BYTES + 1));
        let sent = side.sending(side.send_id, &long).await;
        assert_eq!(sent, Err(CoreError::InvalidInput));
        assert_eq!(draft_text(&service).await.as_deref(), Some(typed));
        let (next, kept) = side.sent(side.send_id, typed).await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        assert_eq!(queued(&service).await[0].0, "hi  there");
        let longest = "x".repeat(MAX_BODY_BYTES);
        side.sent(next, &format!("  {longest}\n")).await;
        assert_eq!(queued(&service).await[1].0, longest);
    });
}

#[test]
fn a_send_that_fails_after_its_write_is_found() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("hello").await, SAVED);
        fail_at(&service, &[StorePoint::AfterWrite]);
        let (next, kept) = side.sent(side.send_id, "hello").await;
        assert!(!kept);
        assert_ne!(next, side.send_id);
        assert_eq!(queued(&service).await, [("hello".into(), side.send_id)]);
        assert_eq!(draft(&service).await, None);
    });
}

#[test]
fn an_unknown_send_is_repeated_with_its_id_and_stored_once() {
    limited(async {
        // As it is, confirmed meanwhile, or also gone from this phone after a server reset.
        for meanwhile in ["nothing", "confirmed", "reset"] {
            let dir = tempfile::tempdir().unwrap();
            let (_app, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            assert_eq!(side.save("hello").await, SAVED);
            fail_at(&service, &[StorePoint::AfterWrite, StorePoint::Lookup]);
            let sent = side.send(side.send_id, "hello").await;
            assert_eq!(sent, DraftSendOutcome::Unknown);
            let sent = side.send(side.send_id, "hello").await;
            assert_eq!(sent, DraftSendOutcome::Unknown);
            service.store.hooks.set(|_, _| Ok(()));
            if meanwhile != "nothing" {
                service.store.run(confirm_all).await.unwrap();
            }
            if meanwhile == "reset" {
                let empty = Snapshot {
                    conversations: vec![],
                    messages: vec![],
                };
                let reset = service
                    .store
                    .run(move |s| s.reset_snapshot(&empty, EventSeq(9)));
                reset.await.unwrap();
                assert!(confirmed(&service).await.is_empty());
            }
            let (next, kept) = side.sent(side.send_id, "hello").await;
            assert!(!kept);
            assert_ne!(next, side.send_id);
            assert_eq!(draft(&service).await, None);
            let one = vec![side.send_id];
            let waiting: Vec<_> = queued(&service).await.into_iter().map(|m| m.1).collect();
            // After the reset the message waits again: the server gets the id that it knows
            // and answers with the original.
            if meanwhile == "confirmed" {
                assert_eq!((waiting, confirmed(&service).await), (vec![], one));
            } else {
                assert_eq!((waiting, confirmed(&service).await), (one, vec![]));
            }
        }
    });
}

/// Otherwise the repeat would remove more than the save it was made from.
#[test]
fn nothing_is_saved_while_a_send_has_no_answer() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("one").await, SAVED);
        fail_at(&service, &[StorePoint::BeforeWrite, StorePoint::Lookup]);
        let sent = side.send(side.send_id, "one").await;
        assert_eq!(sent, DraftSendOutcome::Unknown);
        service.store.hooks.set(|_, _| Ok(()));
        for text in ["one two", ""] {
            let saved = side.save(text).await;
            assert_eq!(saved, Ok(DraftSaveOutcome::SendUnanswered));
            assert_eq!(draft(&service).await, Some(("one".into(), side.send_id)));
        }
        // Another chat is not concerned.
        let other = Side::open_chat(&service, other_chat()).await;
        assert_eq!(other.save("other").await, SAVED);

        let (next, kept) = side.sent(side.send_id, "one").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        assert_eq!(queued(&service).await, [("one".into(), side.send_id)]);
        assert_eq!(side.save(" two").await, SAVED);
        assert_eq!(draft(&service).await, Some((" two".into(), next)));
    });
}

/// The engine was restarted, so it does not know that a send has no answer. The repeat is
/// the first command after the open, and then what was typed on is saved.
#[test]
fn a_repeat_right_after_a_restart_loses_no_completed_save() {
    for stored_first in [true, false] {
        limited(async {
            let dir = tempfile::tempdir().unwrap();
            let (first, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            assert_eq!(side.save("one").await, SAVED);
            let failing: &[StorePoint] = if stored_first {
                &[StorePoint::AfterWrite, StorePoint::Lookup]
            } else {
                &[StorePoint::BeforeWrite, StorePoint::Lookup]
            };
            fail_at(&service, failing);
            let lost = side.send_id;
            assert_eq!(side.send(lost, "one").await, DraftSendOutcome::Unknown);
            let saved = side.save("one two").await;
            assert_eq!(saved, Ok(DraftSaveOutcome::SendUnanswered));
            drop((first, service, side));

            let (_app, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            assert_eq!(side.text, if stored_first { "" } else { "one" });
            let (next, kept) = side.sent(lost, "one").await;
            assert!(!kept);
            assert_eq!(draft(&service).await, None);
            assert_eq!(side.save(" two").await, SAVED);
            assert_eq!(draft(&service).await, Some((" two".into(), next)));
            assert_eq!(queued(&service).await, [("one".into(), lost)]);
        });
    }
}

/// After a failed save the draft is read before the send. If that read fails too, the send
/// has no answer either, and its repeat reads again.
#[test]
fn a_send_whose_draft_can_not_be_read_has_no_answer() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        fail_at(&service, &[StorePoint::AfterWrite]);
        assert_eq!(side.save("one").await, Err(CoreError::Storage));
        fail_at(&service, &[StorePoint::ReadDraft, StorePoint::Lookup]);
        let sent = side.send(side.send_id, "one").await;
        assert_eq!(sent, DraftSendOutcome::Unknown);
        assert!(queued(&service).await.is_empty());
        service.store.hooks.set(|_, _| Ok(()));
        let saved = side.save("one two").await;
        assert_eq!(saved, Ok(DraftSaveOutcome::SendUnanswered));
        assert_eq!(draft(&service).await, Some(("one".into(), side.send_id)));
        let (_, kept) = side.sent(side.send_id, "one").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        assert_eq!(queued(&service).await, [("one".into(), side.send_id)]);

        // With the lookup working the answer is certain, and saving goes on.
        let side = Side::open(&service).await;
        fail_at(&service, &[StorePoint::AfterWrite]);
        assert_eq!(side.save("two").await, Err(CoreError::Storage));
        fail_at(&service, &[StorePoint::ReadDraft]);
        let not_sent = DraftSendOutcome::NotSent {
            send_id: side.send_id,
        };
        assert_eq!(side.send(side.send_id, "two").await, not_sent);
        service.store.hooks.set(|_, _| Ok(()));
        assert_eq!(side.save("two three").await, SAVED);
    });
}

/// With one owner no other text can be stored under the id of a send. If it is, for
/// whatever reason, it stays, under the next id, and the answer says so.
#[test]
fn a_text_that_the_send_was_not_made_from_is_kept_and_reported() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("one").await, SAVED);
        let other = Draft {
            conversation_id: conversation(),
            session_id: stored("").session_id,
            body: b"one two".to_vec(),
            send_id: side.send_id,
        };
        let written = service.store.run(move |s| s.save_draft(&other)).await;
        assert_eq!(written.unwrap(), DraftSaved::Stored);
        let (next, kept) = side.sent(side.send_id, "one").await;
        assert!(kept);
        assert_eq!(draft(&service).await, Some(("one two".into(), next)));
        // The box is empty now, and saving that removes the text.
        assert_eq!(side.save("").await, SAVED);
        assert_eq!(draft(&service).await, None);

        // The same for a draft that an open had to give a new id: the old one is repeated.
        let used = with_used_id(&service, "hello", "kept").await;
        let side = Side::open(&service).await;
        let (next, kept) = side.sent(used, "hello").await;
        assert!(kept);
        assert_eq!(next, side.send_id);
        assert_eq!(draft(&service).await, Some(("kept".into(), next)));
    });
}

/// The engine forgot the owner, and the app repeats a send without an answer.
#[test]
fn an_unknown_send_can_be_repeated_after_a_restart() {
    limited(async {
        for stored_first in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (first, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            let failing: &[StorePoint] = if stored_first {
                &[StorePoint::AfterWrite, StorePoint::Lookup]
            } else {
                &[StorePoint::BeforeWrite, StorePoint::Lookup]
            };
            fail_at(&service, failing);
            let lost = side.send_id;
            assert_eq!(side.send(lost, "hello").await, DraftSendOutcome::Unknown);
            drop((first, service));

            let (_app, service) = app(dir.path()).await;
            let stale = service.save_draft(conversation(), side.ticket, "x".into(), false);
            assert_eq!(stale.await, refused_save(DraftRefused::NotOpen));
            drop(side);
            let side = Side::open(&service).await;
            assert_ne!(side.send_id, lost);
            let (next, kept) = side.sent(lost, "hello").await;
            assert!(!kept);
            // The id that `open` named is still unused.
            assert_eq!(next, side.send_id);
            assert_eq!(queued(&service).await, [("hello".into(), lost)]);
            side.sent(next, "hello").await;
            assert_eq!(queued(&service).await.len(), 2);
        }
    });
}

/// An older id fails for good: from then on the text belongs to the present one, under
/// which it is saved, so that its next send removes that save.
#[test]
fn a_send_that_failed_for_good_goes_on_with_the_present_id() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (first, service) = app(dir.path()).await;
        let lost = Side::open(&service).await.send_id;
        drop((first, service));
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        fail_at(&service, &[StorePoint::BeforeWrite]);
        let present = side.send_id;
        let failed = DraftSendOutcome::NotSent { send_id: present };
        assert_eq!(side.send(lost, "hello").await, failed);
        service.store.hooks.set(|_, _| Ok(()));
        assert_eq!(side.save("hello").await, SAVED);
        let (_, kept) = side.sent(present, "hello").await;
        assert!(!kept);
        assert_eq!(draft(&service).await, None);
        assert_eq!(queued(&service).await, [("hello".into(), present)]);
    });
}

#[test]
fn a_send_that_really_fails_can_be_changed_and_sent_again() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        let mut changes = service.subscribe_changes();
        assert_eq!(side.save("helo").await, SAVED);
        fail_at(&service, &[StorePoint::BeforeWrite]);
        let not_sent = DraftSendOutcome::NotSent {
            send_id: side.send_id,
        };
        assert_eq!(side.send(side.send_id, "helo").await, not_sent);
        assert!(queued(&service).await.is_empty());
        assert_eq!(draft(&service).await, Some(("helo".into(), side.send_id)));
        assert_eq!(
            changes.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        );
        service.store.hooks.set(|_, _| Ok(()));
        assert_eq!(side.save("hello").await, SAVED);
        let (_, kept) = side.sent(side.send_id, "hello").await;
        assert!(!kept);
        assert_eq!(queued(&service).await, [("hello".into(), side.send_id)]);
        assert_eq!(draft(&service).await, None);
    });
}

#[test]
fn a_refused_message_never_touches_the_next_draft() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        let refused = side.send_id;
        let (next, _) = side.sent(refused, "first").await;
        assert_eq!(side.save("second").await, SAVED);
        let expected = Some(("second".to_owned(), next));
        let refuse = |s: &mut Store| {
            let id = s.list_in_creation_order()?[0].client_message_id;
            s.mark_failed(id, "forbidden")
        };
        service.store.run(refuse).await.unwrap();
        assert_eq!(draft(&service).await, expected);
        service.retry(refused).await.unwrap();
        assert_eq!(
            service.pending().await.unwrap()[0].status,
            PendingStatus::Pending
        );
        assert_eq!(draft(&service).await, expected);
        service.store.run(refuse).await.unwrap();
        service.discard(conversation(), refused).await.unwrap();
        assert!(queued(&service).await.is_empty());
        assert_eq!(draft(&service).await, expected);
        let (_, kept) = side.sent(next, "second").await;
        assert!(!kept);
    });
}

/// Stores a message and, beside it, a draft with the same id, as a killed app leaves them.
async fn with_used_id(service: &Service, message: &str, text: &str) -> ClientMessageId {
    let side = Side::open(service).await;
    let send = pending_send(side.send_id, conversation(), message.into()).unwrap();
    let left = Draft {
        conversation_id: conversation(),
        session_id: stored("").session_id,
        body: text.as_bytes().to_vec(),
        send_id: side.send_id,
    };
    let both = service.store.run(move |s| {
        s.enqueue(&send)?;
        s.save_draft(&left)
    });
    assert_eq!(both.await.unwrap(), DraftSaved::Stored);
    side.send_id
}

#[test]
fn a_draft_whose_id_was_sent_is_kept_under_a_new_id() {
    limited(async {
        for (text, is_confirmed) in [
            ("other text", false),
            (" hello ", false),
            ("hello", false),
            ("hello", true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (_app, service) = app(dir.path()).await;
            let used = with_used_id(&service, "hello", text).await;
            if is_confirmed {
                service.store.run(confirm_all).await.unwrap();
            }
            let before = (queued(&service).await, confirmed(&service).await);
            let stopped = killed(dir.path());

            // The new id can't be saved: no text without it, and nothing is lost.
            let earlier = Side::open_chat(&service, other_chat()).await;
            fail_at(&service, &[StorePoint::NewId]);
            let opened = service.open_draft(conversation()).await;
            assert_eq!(opened, Err(CoreError::Storage));
            assert_eq!(draft(&service).await, Some((text.into(), used)));
            assert_eq!(earlier.save("still the owner").await, SAVED);
            service.store.hooks.set(|_, _| Ok(()));

            // Here, and where the app was stopped before the new id was saved.
            let (_other_app, restarted) = app(stopped.path()).await;
            for service in [&service, &restarted] {
                let side = Side::open(service).await;
                assert_eq!(side.text, text);
                assert_ne!(side.send_id, used);
                assert_eq!(draft(service).await, Some((text.into(), side.send_id)));
                let again = Side::open(service).await;
                assert_eq!((again.text, again.send_id), (text.into(), side.send_id));
                let after = (queued(service).await, confirmed(service).await);
                assert_eq!(after, before);
            }
        }
    });
}

#[test]
fn a_failed_open_leaves_the_present_owner() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let used = with_used_id(&service, "hello", "kept").await;
        let owner = Side::open(&service).await;
        let used_again = Draft {
            conversation_id: conversation(),
            session_id: stored("").session_id,
            body: b"kept".to_vec(),
            send_id: used,
        };
        let write = service.store.run(move |s| s.save_draft(&used_again));
        assert_eq!(write.await.unwrap(), DraftSaved::Stored);
        fail_at(&service, &[StorePoint::NewId]);
        assert!(service.open_draft(conversation()).await.is_err());
        service.store.hooks.set(|_, _| Ok(()));
        assert_eq!(owner.save("mine").await, SAVED);
        assert_eq!(draft(&service).await, Some(("mine".into(), owner.send_id)));
    });
}

/// The id belongs to a message with another text. The draft has its new id before the next
/// try, so a stop right after that one leaves the message only.
#[test]
fn an_id_that_is_taken_gives_the_draft_a_new_one_first() {
    limited(async {
        for new_id_fails in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (_app, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            assert_eq!(side.save("mine").await, SAVED);
            let taken = side.send_id;
            let send = pending_send(taken, conversation(), "something else".into()).unwrap();
            service.store.run(move |s| s.enqueue(&send)).await.unwrap();
            if new_id_fails {
                fail_at(&service, &[StorePoint::NewId]);
            }
            let DraftSendOutcome::NotSent { send_id: next } = side.send(taken, "mine").await else {
                panic!("the id is taken");
            };
            assert_ne!(next, taken);
            assert_eq!(queued(&service).await.len(), 1);
            let expected = if new_id_fails { taken } else { next };
            assert_eq!(draft(&service).await, Some(("mine".into(), expected)));
            if new_id_fails {
                // Without the new id nothing is sent.
                let not_sent = DraftSendOutcome::NotSent { send_id: next };
                assert_eq!(side.send(next, "mine").await, not_sent);
                assert_eq!(queued(&service).await.len(), 1);
                service.store.hooks.set(|_, _| Ok(()));
            }
            let (_, kept) = side.sent(next, "mine").await;
            assert!(!kept);
            assert_eq!(draft(&service).await, None);
            let expected = [("something else".into(), taken), ("mine".into(), next)];
            assert_eq!(queued(&service).await, expected);
        }
    });
}

// --- Announcements --------------------------------------------------------------------

#[test]
fn only_the_save_on_leaving_and_a_send_are_announced() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        let mut changes = service.subscribe_changes();
        let none = Err(broadcast::error::TryRecvError::Empty);
        let leave = |text: String| {
            let (service, ticket) = (service.clone(), side.ticket);
            async move {
                let saved = service.save_draft(conversation(), ticket, text, true);
                within("the last save", saved).await
            }
        };
        assert_eq!(side.save("typing").await, SAVED);
        assert_eq!(side.save("").await, SAVED);
        assert_eq!(changes.try_recv(), none);

        let (mut entered, release) = hang(&service);
        let leaving = tokio::spawn(leave("last words".into()));
        within("the last save", entered.recv()).await.unwrap();
        assert_eq!(changes.try_recv(), none);
        release.send(()).unwrap();
        assert_eq!(within("the last save", leaving).await.unwrap(), SAVED);
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));

        // An earlier save was not announced, so a last one that fails is told as well.
        let too_long = "x".repeat(relay_storage::DRAFT_MAX_BYTES + 1);
        assert_eq!(leave(too_long).await, Ok(DraftSaveOutcome::TooLong));
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));
        fail_at(&service, &[StorePoint::BeforeWrite]);
        assert_eq!(leave("x".into()).await, Err(CoreError::Storage));
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));
        service.store.hooks.set(|_, _| Ok(()));

        let (_, kept) = side.sent(side.send_id, "last words").await;
        assert!(!kept);
        let queued = ChatChange::PendingChanged(Some(conversation()));
        assert_eq!(changes.try_recv(), Ok(queued));
        let signal = service.outbound_signal();
        within("the sender's wake-up", signal.notified()).await;

        let new = Side::open(&service).await;
        let refused = refused_save(DraftRefused::Replaced);
        assert_eq!(leave("late".into()).await, refused);
        drop(new);
        assert_eq!(changes.try_recv(), none);
    });
}

/// The disk hangs right before the write: nobody hears of a send that may still fail.
#[test]
fn a_successful_send_is_announced_only_after_its_commit() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("text").await, SAVED);
        let mut changes = service.subscribe_changes();
        let none = Err(broadcast::error::TryRecvError::Empty);
        let (mut entered, release) = hang(&service);
        let send = tokio::spawn(side.sending(side.send_id, "text"));
        within("the send", entered.recv()).await.unwrap();
        assert_eq!(changes.try_recv(), none);
        release.send(()).unwrap();
        let change = within("the change", changes.recv()).await;
        let queued_here = ChatChange::PendingChanged(Some(conversation()));
        assert_eq!(change, Ok(queued_here));
        assert_eq!(queued(&service).await, [("text".into(), side.send_id)]);
        assert_eq!(draft(&service).await, None);
        let sent = within("the send", send).await.unwrap();
        assert!(matches!(
            sent,
            Ok(DraftSendOutcome::Sent {
                draft_kept: false,
                ..
            })
        ));
        assert_eq!(changes.try_recv(), none);
    });
}

// --- The chat list ----------------------------------------------------------------------

/// The unsent text that the list shows for the first chat.
async fn draft_line<B: AccountApi>(service: &Service<B>) -> Option<String> {
    let list = within("the list", service.overviews()).await.unwrap();
    let here = |row: &&ConversationOverview| row.conversation.id == conversation();
    let row = list.iter().find(here).unwrap();
    let single = within("the row", service.overview(conversation())).await;
    assert_eq!(single.unwrap().as_ref(), Some(row));
    row.draft_preview.clone()
}

#[test]
fn the_list_follows_leaving_reading_emptying_and_sending() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let places = async || {
            let list = within("the list", service.overviews()).await.unwrap();
            let place = |row: ConversationOverview| row.conversation.id;
            list.into_iter().map(place).collect::<Vec<_>>()
        };
        let before = places().await;
        let side = Side::open(&service).await;
        let mut changes = service.subscribe_changes();
        let none = Err(broadcast::error::TryRecvError::Empty);
        let leave = async |ticket, text: &str| {
            let saved = service.save_draft(conversation(), ticket, text.into(), true);
            assert_eq!(within("the last save", saved).await, SAVED);
        };
        assert_eq!(side.save("last wo").await, SAVED);
        leave(side.ticket, "last words").await;
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));
        assert_eq!(draft_line(&service).await.as_deref(), Some("last words"));

        // A new message goes first until it is read.
        let news = ConfirmedMessage {
            id: "00000000-0000-0000-0001-000000000001".parse().unwrap(),
            conversation_id: conversation(),
            sender_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            client_message_id: "00000000-0000-0000-0002-000000000001".parse().unwrap(),
            sequence_number: SequenceNumber(1),
            body: b"news".to_vec(),
            created_at: "2026-12-26T00:00:00Z".into(),
            parked: false,
        };
        let own = stored("").user_id;
        let arrived = service
            .store
            .run(move |s| s.apply_batch(&[news], EventSeq(1), own).map(|_| ()));
        arrived.await.unwrap();
        assert_eq!(draft_line(&service).await, None);
        let read = service.mark_read(conversation(), SequenceNumber(1));
        within("the reading", read).await.unwrap();
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));
        assert_eq!(draft_line(&service).await.as_deref(), Some("last words"));

        leave(side.ticket, " ").await;
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));
        assert_eq!(draft_line(&service).await, None);

        leave(side.ticket, "text").await;
        assert_eq!(changes.try_recv(), Ok(ChatChange::ConversationsChanged));
        assert_eq!(draft_line(&service).await.as_deref(), Some("text"));
        side.sent(side.send_id, "text").await;
        let queued = ChatChange::PendingChanged(Some(conversation()));
        assert_eq!(changes.try_recv(), Ok(queued));
        assert_eq!(draft_line(&service).await, None);
        let row = service.overview(conversation()).await.unwrap().unwrap();
        assert_eq!(row.preview.as_deref(), Some("text"));
        assert_eq!(changes.try_recv(), none);
        assert_eq!(places().await, before);
    });
}

/// A read of the list waits behind a hanging save while the user signs out. Even when the
/// sign-out can't delete the drafts, the list doesn't show them any more.
#[test]
fn the_list_shows_no_draft_of_a_signed_out_session() {
    limited(async {
        for step_fails in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            drop(app(dir.path()).await);
            let app = App::start_hooked(
                dir.path(),
                Some(Arc::new(move |_| {
                    if step_fails {
                        Err(StorageError::Database)
                    } else {
                        Ok(())
                    }
                })),
            );
            app.account.restore(stored("first")).await.unwrap();
            let service = app.open().await;
            let side = Side::open(&service).await;
            assert_eq!(side.save("text").await, SAVED);
            assert_eq!(draft_line(&service).await.as_deref(), Some("text"));
            let (mut entered, release) = hang(&service);
            let save = tokio::spawn(side.saving("text"));
            within("the save", entered.recv()).await.unwrap();
            let mut list = Box::pin(service.overviews());
            assert!(is_waiting(list.as_mut()));
            within("the sign-out", app.account.logout()).await.unwrap();
            release.send(()).unwrap();
            let list = within("the list", list).await.unwrap();
            assert!(!list.is_empty());
            assert!(list.iter().all(|row| row.draft_preview.is_none()));
            // The mark stops the save if there is one.
            let expected = if step_fails {
                SAVED
            } else {
                refused_save(DraftRefused::SessionEnded)
            };
            assert_eq!(within("the save", save).await.unwrap(), expected);
            assert_eq!(draft(&service).await.is_some(), step_fails);
            assert_eq!(draft_line(&service).await, None);
            // Nor does the next session on this phone.
            app.account.restore(next_session()).await.unwrap();
            assert_eq!(draft_line(&app.open().await).await, None);
            // Nor another user who is in the same chat.
            within("the sign-out", app.account.logout()).await.unwrap();
            let other = StoredSession {
                user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                session_id: "00000000-0000-0000-0000-000000000005".parse().unwrap(),
                ..stored("other")
            };
            app.account.restore(other).await.unwrap();
            let service = app.open().await;
            add_chats(&service).await;
            assert_eq!(draft_line(&service).await, None);
        }
    });
}

// --- Sign-out, restore and stop -------------------------------------------------------

#[test]
fn after_a_sign_out_every_command_is_refused() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("text").await, SAVED);
        let mut changes = service.subscribe_changes();
        within("the sign-out", app.account.logout()).await.unwrap();
        let ended = DraftRefused::SessionEnded;
        let leaving = service.save_draft(conversation(), side.ticket, "late".into(), true);
        assert_eq!(leaving.await, refused_save(ended));
        let sent = side.sending(side.send_id, "late").await;
        assert_eq!(sent, refused_send(ended));
        let opened = service.open_draft(conversation()).await;
        assert_eq!(opened, Err(CoreError::NotSignedIn));
        assert!(changes.try_recv().is_err());
        assert!(queued(&service).await.is_empty());
        // Killed before the credentials are deleted, then started offline.
        let restarted = App::offline(dir.path(), &stored("first")).await;
        let side = Side::open(&restarted.open().await).await;
        assert_eq!(side.text, "");
        assert_eq!(side.save("new").await, SAVED);
    });
}

/// A save hangs right before its write, and behind it waits a second one. The sign-out waits
/// for neither. Even without a mark, as when its own part fails, the second writes nothing.
///
/// Not covered: a disk that hangs inside the write holds the database, so the sign-out goes
/// on at its limit without a mark, which ADR-061 allows.
#[test]
fn a_hanging_save_does_not_hold_up_a_sign_out() {
    limited(async {
        for step_fails in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            drop(app(dir.path()).await);
            let app = App::start_hooked(
                dir.path(),
                Some(Arc::new(move |_| {
                    if step_fails {
                        Err(StorageError::Database)
                    } else {
                        Ok(())
                    }
                })),
            );
            app.account.restore(stored("first")).await.unwrap();
            let service = app.open().await;
            let side = Side::open(&service).await;
            let (mut entered, release) = hang(&service);
            let first = tokio::spawn(side.saving("first"));
            within("the save", entered.recv()).await.unwrap();
            let mut second = Box::pin(side.saving("second"));
            assert!(is_waiting(second.as_mut()));
            let mut send = Box::pin(side.sending(side.send_id, "third"));
            assert!(is_waiting(send.as_mut()));
            within("the sign-out", app.account.logout()).await.unwrap();
            release.send(()).unwrap();
            // The first had passed the check in memory; the mark stops it if there is one.
            let ended = DraftRefused::SessionEnded;
            let expected = if step_fails {
                SAVED
            } else {
                refused_save(ended)
            };
            assert_eq!(within("the save", first).await.unwrap(), expected);
            let second = within("the second save", second).await;
            assert_eq!(second, refused_save(ended));
            let send = within("the send", send).await;
            assert_eq!(send, refused_send(ended));
            assert!(queued(&service).await.is_empty());
            assert_ne!(draft_text(&service).await.as_deref(), Some("second"));
            // The next session never sees any of it.
            app.account.restore(next_session()).await.unwrap();
            assert_eq!(Side::open(&app.open().await).await.text, "");
        }
    });
}

/// The sign-out has committed its local part but not ended the session in memory yet.
#[test]
fn a_sign_out_that_has_begun_refuses_every_command() {
    limited(async {
        for begun in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            drop(app(dir.path()).await);
            let (hook, mut steps, release) = gated();
            release.send(()).unwrap();
            let app = App::start_hooked(dir.path(), Some(hook));
            app.account.restore(stored("first")).await.unwrap();
            let service = app.open().await;
            let side = Side::open(&service).await;
            service.drafts.as_ref().unwrap().state.lock().await.begun = begun;
            let mut leaving = Box::pin(app.account.logout());
            assert!(is_waiting(leaving.as_mut()));
            for _ in 0..2 {
                within("the step", steps.recv()).await.unwrap();
            }
            assert!(app.account.session_snapshot().active().is_some());
            let ended = DraftRefused::SessionEnded;
            let opened = within("the open", service.open_draft(conversation())).await;
            assert_eq!(opened, Err(CoreError::NotSignedIn));
            assert_eq!(side.save("late").await, refused_save(ended));
            let sent = side.sending(side.send_id, "late").await;
            assert_eq!(sent, refused_send(ended));
            within("the sign-out", leaving).await.unwrap();
            // The mark is still there, so nothing late can be stored without the engine either.
            let late = Draft {
                conversation_id: conversation(),
                session_id: stored("").session_id,
                body: b"late".to_vec(),
                send_id: side.send_id,
            };
            let saved = service.store.run(move |s| s.save_draft(&late)).await;
            assert_eq!(saved.unwrap(), DraftSaved::SessionEnded);
        }
    });
}

/// The clean-up at opening failed, so the mark of the interrupted sign-out is still there.
#[test]
fn an_open_repeats_a_clean_up_that_failed() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (first, service) = app(dir.path()).await;
        let side = Side::open(&service).await;
        assert_eq!(side.save("text").await, SAVED);
        within("the sign-out", first.account.logout())
            .await
            .unwrap();
        drop((first, service, side));

        let app = App::start(dir.path());
        app.fake.refresh_error(CoreError::Network);
        app.account.restore(stored("first")).await.unwrap();
        app.chat.lock().await.begin_fails = true;
        let service = app.open().await;
        let marked = Draft {
            conversation_id: conversation(),
            session_id: stored("").session_id,
            body: b"x".to_vec(),
            send_id: new_send_id(),
        };
        let saved = service.store.run(move |s| s.save_draft(&marked)).await;
        assert_eq!(saved.unwrap(), DraftSaved::SessionEnded);
        // It waits for the lock under which a sign-out writes its mark.
        let opening = service.drafts.as_ref().unwrap().opening.clone();
        let held = opening.lock_owned().await;
        let mut open = Box::pin(service.open_draft(conversation()));
        assert!(is_waiting(open.as_mut()));
        assert!(service.drafts.as_ref().unwrap().state.try_lock().is_err());
        drop(held);
        let opened = within("the open", open).await.unwrap();
        assert_eq!(opened.text, "");
        let side = Side::open(&service).await;
        assert_eq!(side.save("new").await, SAVED);
        drop((app, service, side));
        let app = App::offline(dir.path(), &stored("first")).await;
        assert_eq!(Side::open(&app.open().await).await.text, "new");
    });
}

/// The step of a sign-out hangs and keeps the lock that a repeated clean-up needs.
#[test]
fn an_open_behind_a_hanging_sign_out_ends_with_it() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        drop(app(dir.path()).await);
        let (hook, mut steps, release) = gated();
        let app = App::start_hooked(dir.path(), Some(hook));
        app.account.restore(stored("first")).await.unwrap();
        app.chat.lock().await.begin_fails = true;
        let service = app.open().await;
        tokio::time::pause();
        let mut leaving = Box::pin(app.account.logout());
        assert!(is_waiting(leaving.as_mut()));
        within("the step", steps.recv()).await.unwrap();
        let mut opening = Box::pin(service.open_draft(conversation()));
        assert!(is_waiting(opening.as_mut()));
        let limit = crate::chat::local_drafts::SIGN_OUT_LIMIT + std::time::Duration::from_millis(1);
        tokio::time::advance(limit).await;
        tokio::time::resume();
        within("the sign-out", leaving).await.unwrap();
        assert!(is_waiting(opening.as_mut()));
        release.send(()).unwrap();
        let opened = within("the open", opening).await;
        assert_eq!(opened, Err(CoreError::NotSignedIn));
    });
}

/// Another sign-in, or the same session restored: the owner has to open again, and what
/// still waits for the old store writes nothing.
#[test]
fn a_changed_session_has_no_owner() {
    limited(async {
        let same = stored("first");
        for (next, why) in [
            (same, DraftRefused::NotOpen),
            (next_session(), DraftRefused::SessionEnded),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (app, service) = app(dir.path()).await;
            let side = Side::open(&service).await;
            assert_eq!(side.save("text").await, SAVED);
            let lock = service.drafts.as_ref().unwrap().state.clone();
            let held = lock.lock_owned().await;
            let mut waiting = Box::pin(side.saving("late"));
            assert!(is_waiting(waiting.as_mut()));
            app.account.restore(next.clone()).await.unwrap();
            let service = app.open().await;
            let owner = Side::open(&service).await;
            let kept = if why == DraftRefused::NotOpen {
                "text"
            } else {
                ""
            };
            assert_eq!(owner.text, kept);
            drop(held);
            assert_eq!(within("the late save", waiting).await, refused_save(why));
            let old = service.save_draft(conversation(), side.ticket, "late".into(), false);
            assert_eq!(old.await, refused_save(DraftRefused::Replaced));
            assert_eq!(Side::open(&service).await.text, kept);
        }
    });
}

/// The real engine is stopped while one command hangs and another waits behind it.
#[test]
fn an_engine_stop_ends_what_waits_and_the_next_start_shows_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let engine: Arc<EngineRuntime> = engine();
    let (runner, path) = (engine.clone(), dir.path().to_path_buf());
    let (side, mut entered, release) = on_engine(&engine, async move {
        let service: Service<NetworkAccountApi> = engine_store(&runner, path).await;
        let side = Side::open(&service).await;
        let (entered, release) = hang(&service);
        (side, entered, release)
    });
    let hanging = engine.spawn(side.saving("last words"));
    let hangs = on_engine(&engine, async move { entered.recv().await });
    assert!(hangs.is_some());
    let waiting = engine.spawn(side.saving("too late"));
    let sending = engine.spawn(side.sending(side.send_id, "too late"));
    engine
        .shutdown_with_timeout(std::time::Duration::ZERO)
        .unwrap();
    assert!(hanging.is_finished() && waiting.is_finished() && sending.is_finished());

    let engine = EngineRuntime::start_on(engine, engine_config()).unwrap();
    let (runner, path) = (engine.clone(), dir.path().to_path_buf());
    let opening = engine.spawn(async move {
        let service = engine_store(&runner, path).await;
        let side = Side::open(&service).await;
        (side.text, queued(&service).await.len())
    });
    release.send(()).unwrap();
    let (done, result) = std::sync::mpsc::channel();
    engine.spawn(async move { done.send(opening.await.unwrap()) });
    let found = result.recv_timeout(std::time::Duration::from_secs(20));
    assert_eq!(found.unwrap(), ("last words".into(), 0));
    engine.shutdown().unwrap();
}

#[test]
fn no_answer_shows_text_in_its_debug_output() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let (_app, service) = app(dir.path()).await;
        let marker = "zebra-crossing";
        let side = Side::open(&service).await;
        let mut seen = vec![format!("{:?}", side.save(marker).await)];
        seen.push(format!("{:?}", service.open_draft(conversation()).await));
        fail_at(&service, &[StorePoint::ReadDraft]);
        let error = service.open_draft(conversation()).await.unwrap_err();
        seen.push(format!("{error} {error:?}"));
        service.store.hooks.set(|_, _| Ok(()));
        let side = Side::open(&service).await;
        fail_at(&service, &[StorePoint::BeforeWrite]);
        let error = side.save(marker).await.unwrap_err();
        seen.push(format!("{error} {error:?}"));
        seen.push(format!("{:?}", side.sending(side.send_id, marker).await));
        fail_at(&service, &[StorePoint::BeforeWrite, StorePoint::Lookup]);
        let unknown = side.send(side.send_id, marker).await;
        assert_eq!(unknown, DraftSendOutcome::Unknown);
        seen.push(format!("{unknown:?}"));
        let unanswered = side.save(marker).await;
        assert_eq!(unanswered, Ok(DraftSaveOutcome::SendUnanswered));
        seen.push(format!("{unanswered:?}"));
        service.store.hooks.set(|_, _| Ok(()));
        seen.push(format!("{:?}", side.sending(side.send_id, marker).await));
        let error = side.sending(side.send_id, " ").await.unwrap_err();
        seen.push(format!("{error} {error:?}"));
        let too_long = marker.repeat(1024);
        let error = side.sending(side.send_id, &too_long).await.unwrap_err();
        seen.push(format!("{error} {error:?}"));
        for output in seen {
            assert!(!output.contains("zebra"), "{output}");
        }
    });
}

#[test]
fn a_service_without_a_session_refuses_drafts() {
    limited(async {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::StoreHandle::open(dir.path().join("store.db"), KEY);
        let account = Arc::new(AccountService::new(Fake::default()));
        let api = crate::chat::local_drafts::tests::api();
        let user = stored("").user_id;
        let service = ChatService::new(api, account, user, store.await.unwrap());
        let opened = service.open_draft(conversation()).await;
        assert_eq!(opened, Err(CoreError::NotSignedIn));
        let saved = service.save_draft(conversation(), DraftTicket(1), "x".into(), false);
        assert_eq!(saved.await, refused_save(DraftRefused::SessionEnded));
    });
}

#[test]
fn saved_messages_follow_the_session_and_announce_changes() {
    limited(async {
        use crate::chat::saved::SaveMessageResult;
        let dir = tempfile::tempdir().unwrap();
        let (app, service) = app(dir.path()).await;
        let message = ConfirmedMessage {
            id: "00000000-0000-0000-0000-000000000101".parse().unwrap(),
            conversation_id: conversation(),
            sender_id: stored("").user_id,
            client_message_id: "00000000-0000-0000-0000-000000000102".parse().unwrap(),
            sequence_number: SequenceNumber(1),
            body: b"private text".to_vec(),
            created_at: "2026-01-01T00:00:00Z".into(),
            parked: false,
        };
        let copy = message.clone();
        service
            .store
            .run(move |store| store.upsert_confirmed(&copy, stored("").user_id))
            .await
            .unwrap();
        let mut changes = service.subscribe_changes();
        assert_eq!(
            service
                .save_message(conversation(), message.id)
                .await
                .unwrap(),
            SaveMessageResult::Saved
        );
        assert_eq!(
            changes.try_recv().unwrap(),
            ChatChange::MessagesChanged(conversation())
        );
        assert!(changes.try_recv().is_err());
        let rows = service
            .saved_messages(Some(conversation()), Some("PRIVATE".into()))
            .await
            .unwrap();
        assert_eq!(rows.items.len(), 1);
        assert!(rows.unavailable.is_empty());
        assert!(!format!("{rows:?}").contains("private text"));
        assert!(
            service
                .saved_message_ids()
                .await
                .unwrap()
                .contains(&message.id)
        );
        assert_eq!(
            service
                .messages_back_to(conversation(), message.id)
                .await
                .unwrap()
                .unwrap()
                .len(),
            1
        );
        service.unsave_message(message.id).await.unwrap();
        assert_eq!(
            changes.try_recv().unwrap(),
            ChatChange::MessagesChanged(conversation())
        );
        assert!(changes.try_recv().is_err());
        assert!(service.saved_message_ids().await.unwrap().is_empty());
        drop(app);
    });
}
