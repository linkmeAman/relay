use super::*;
use crate::{
    chat::local_drafts::{
        Step as SignOutStep,
        tests::{App, engine, next_session, on_engine},
    },
    chat_runtime::support::{Fake, stored, within},
};
use accept::accept;
use relay_storage::{StorageError, Store};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread::JoinHandle,
    time::Duration,
};
use tokio::sync::oneshot;

#[path = "../../../relay-network/tests/support/accept.rs"]
mod accept;

const ID: &str = "00000000-0000-0000-0000-000000000010";
const NEXT: &str = "00000000-0000-0000-0000-000000000020";
const CARD: &str = "00000000-0000-0000-0000-000000000011";
const OTHER_CARD: &str = "00000000-0000-0000-0000-000000000012";
const STATUS: &str = "GET /v1/matching/status";
const MEMBERSHIP: &str = "GET /v1/matching/membership ";
const JOIN: &str = "POST /v1/matching/membership ";
const PICTURE: &str = "GET /v1/matching/pictures/";
const SAVE: &str = "PUT /v1/matching/membership/00000000-0000-0000-0000-000000000010/answers";
const AVAILABLE: &str =
    r#"{"available":true,"membership_id":"00000000-0000-0000-0000-000000000010"}"#;
const NOT_AVAILABLE: &str = r#"{"available":false}"#;
const LISTED_OFF: &str =
    r#"{"available":false,"membership_id":"00000000-0000-0000-0000-000000000010"}"#;
const SAVED: &str =
    r#"{"results":[{"card_id":"00000000-0000-0000-0000-000000000011","status":"saved"}]}"#;
const JPEG: &[u8] = b"\xff\xd8\xffx";

fn uuid(id: &str) -> Uuid {
    id.parse().unwrap()
}

fn member(id: &str) -> String {
    format!(
        r#"{{"id":"{id}","profile":{{"nickname":"n","city":"c","language":"en","intent":"open","humour_tags":[]}},"introductions":true,"paused":true,"consent_version":"1","generation":2}}"#
    )
}

fn membership(id: &str) -> String {
    format!(
        r#"{{"membership":{},"newest":"{id}","refused":false,"answered":0}}"#,
        member(id)
    )
}

fn joined(id: &str) -> String {
    format!(
        r#"{{"outcome":"joined","membership":{},"newest":null}}"#,
        member(id)
    )
}

fn error(code: &str) -> String {
    format!(r#"{{"code":"{code}","message":"rejected"}}"#)
}

/// One expected request and its answer. Status 0 closes the connection without one.
struct Exchange {
    request: &'static str,
    contains: &'static str,
    status: u16,
    body: Vec<u8>,
    gate: Option<(oneshot::Sender<()>, mpsc::Receiver<()>)>,
}

/// Tells when a request has arrived and holds its answer until released.
struct Gate {
    arrived: oneshot::Receiver<()>,
    release: mpsc::Sender<()>,
}

fn on(request: &'static str, status: u16, body: impl Into<Vec<u8>>) -> Exchange {
    Exchange {
        request,
        contains: "",
        status,
        body: body.into(),
        gate: None,
    }
}

impl Exchange {
    fn containing(mut self, text: &'static str) -> Self {
        self.contains = text;
        self
    }

    fn gated(mut self) -> (Self, Gate) {
        let (arrive, arrived) = oneshot::channel();
        let (release, released) = mpsc::channel();
        self.gate = Some((arrive, released));
        (self, Gate { arrived, release })
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut byte = [0];
    while !data.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        data.push(byte[0]);
    }
    let mut text = String::from_utf8(data).unwrap();
    let length = text
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    text.push_str(&String::from_utf8(body).unwrap());
    text
}

fn answer(stream: &mut TcpStream, status: u16, body: &[u8]) {
    if status == 0 {
        return;
    }
    let head = format!(
        "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    // The client may have given up on a held answer.
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

/// Answers the expected requests in this order; a held one doesn't stop those after it.
struct Server {
    url: String,
    thread: JoinHandle<TcpListener>,
}

impl Server {
    fn start(exchanges: Vec<Exchange>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let mut held = Vec::new();
            for exchange in exchanges {
                let mut stream = accept(&listener);
                let request = read_request(&mut stream);
                assert!(request.starts_with(exchange.request), "{request}");
                assert!(request.contains(exchange.contains), "{request}");
                let Some((arrive, released)) = exchange.gate else {
                    answer(&mut stream, exchange.status, &exchange.body);
                    continue;
                };
                arrive.send(()).unwrap();
                held.push(std::thread::spawn(move || {
                    let _ = released.recv_timeout(Duration::from_secs(10));
                    answer(&mut stream, exchange.status, &exchange.body);
                }));
            }
            for thread in held {
                thread.join().unwrap();
            }
            listener
        });
        Self { url, thread }
    }

    /// Every expected request has come, and no other one.
    async fn finish(self) {
        let joined = tokio::task::spawn_blocking(move || self.thread.join());
        let listener = within("the server", joined).await.unwrap().unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

struct Phone {
    service: Arc<TasteService<Fake>>,
    account: Arc<AccountService<Fake>>,
    fake: Fake,
    store: StoreHandle,
    cancel: CancellationToken,
    _dir: tempfile::TempDir,
}

type Prepare = fn(&mut Store) -> Result<(), StorageError>;

fn a_member(store: &mut Store) -> Result<(), StorageError> {
    store.set_taste_membership(stored("").session_id, ID)
}

/// A member with one answer that waits to be sent.
fn waiting(store: &mut Store) -> Result<(), StorageError> {
    a_member(store)?;
    store.save_taste_answer(ID, CARD, "like", None)
}

/// A member with one answer that was sent.
fn sent(store: &mut Store) -> Result<(), StorageError> {
    waiting(store)?;
    store.confirm_taste_answer(ID, CARD, 1)
}

impl Phone {
    /// A phone that was restarted after `prepare` and sends what waits by itself.
    async fn start(url: &str, prepare: Prepare) -> Self {
        Self::tracked(url, prepare, CancellationToken::new(), |task| {
            drop(tokio::spawn(task));
        })
        .await
    }

    /// A phone that sends only when a test calls `flush`.
    async fn manual(url: &str, prepare: Prepare) -> Self {
        Self::tracked(url, prepare, CancellationToken::new(), drop).await
    }

    async fn tracked(
        url: &str,
        prepare: Prepare,
        cancel: CancellationToken,
        track: impl FnOnce(Forwarder) + Send,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        prepare(&mut Store::open(&path, &[9; 32]).unwrap()).unwrap();
        let store = StoreHandle::open(path, [9; 32]).await.unwrap();
        let fake = Fake::default();
        let account = Arc::new(AccountService::new(fake.clone()));
        account.restore(stored("refresh")).await.unwrap();
        let service = TasteService::new(
            ApiClient::new(url.into()).unwrap(),
            account.clone(),
            store.clone(),
            stored("").user_id,
            cancel.clone(),
            track,
        )
        .await
        .unwrap();
        Self {
            service,
            account,
            fake,
            store,
            cancel,
            _dir: dir,
        }
    }

    async fn membership(&self) -> Option<String> {
        self.store.run(|s| s.taste_membership()).await.unwrap()
    }

    /// Revision and sent revision of every stored answer.
    async fn revisions(&self) -> Vec<(i64, i64)> {
        let rows = self.store.run(|s| s.taste_answers(ID, false)).await;
        let rows = rows.unwrap().into_iter();
        rows.map(|r| (r.revision, r.sent_revision)).collect()
    }

    async fn has_picture(&self, hash: &str) -> bool {
        let hash = hash.to_owned();
        let found = self.store.run(move |s| s.taste_picture(ID, &hash)).await;
        found.unwrap().is_some()
    }

    async fn all_sent(&self) {
        let mut unsent = self.service.watch_unsent();
        let sent = unsent.wait_for(|unsent| !unsent);
        drop(within("sending", sent).await.unwrap());
    }

    fn picture(&self, hash: &str) -> tokio::task::JoinHandle<Result<Vec<u8>, CoreError>> {
        let (service, hash) = (self.service.clone(), hash.to_owned());
        tokio::spawn(async move { service.picture(hash).await })
    }
}

fn join_request() -> JoinRequest {
    JoinRequest {
        after: None,
        adult: true,
        consent_version: "1".into(),
        introductions: false,
        profile: Some(profile()),
    }
}

fn profile() -> Profile {
    Profile {
        nickname: "n".into(),
        city: "c".into(),
        language: "en".into(),
        intent: Intent::Open,
        humour_tags: vec![],
    }
}

#[tokio::test]
async fn stale_response_keeps_its_own_code() {
    let error_value: CoreError = relay_network::Error::Api(relay_network::ApiError {
        status: 409,
        code: HttpErrorCode::Stale,
    })
    .into();
    assert_eq!(error_value, CoreError::Stale);
    assert_eq!(error_value.code(), "stale");

    let server = Server::start(vec![on(
        "PUT /v1/matching/membership/",
        409,
        error("stale"),
    )]);
    let phone = Phone::start(&server.url, sent).await;
    let body = PausedRequest {
        generation: 1,
        paused: true,
    };
    let result = within("the change", phone.service.paused(uuid(ID), body)).await;
    assert_eq!(result.err(), Some(CoreError::Stale));
    assert_eq!(phone.membership().await.as_deref(), Some(ID));
    assert_eq!(phone.revisions().await, [(1, 1)]);
    server.finish().await;
}

#[tokio::test]
async fn later_answer_stays_pending_until_its_own_send() {
    let (first, gate) = on(SAVE, 200, SAVED).containing("\"revision\":1").gated();
    let server = Server::start(vec![
        on(STATUS, 200, AVAILABLE),
        first,
        on(SAVE, 200, SAVED).containing("\"revision\":2"),
    ]);
    let phone = Phone::start(&server.url, a_member).await;
    let (id, card) = (uuid(ID), uuid(CARD));
    let answer = |answer| phone.service.answer(id, card, answer, None);
    answer(CardAnswer::Like).await.unwrap();
    within("the first send", gate.arrived).await.unwrap();
    answer(CardAnswer::Pass).await.unwrap();
    gate.release.send(()).unwrap();
    phone.all_sent().await;
    assert_eq!(phone.revisions().await, [(2, 2)]);
    server.finish().await;
}

#[tokio::test]
async fn offline_answer_retries_after_reconnect_delay() {
    let (second, mut gate) = on(SAVE, 200, SAVED).gated();
    let server = Server::start(vec![on(STATUS, 200, AVAILABLE), on(SAVE, 0, ""), second]);
    // The answer was stored before a restart.
    let phone = Phone::start(&server.url, waiting).await;
    assert!(*phone.service.watch_unsent().borrow());
    let mut retry = phone.service.retry_started.subscribe();
    drop(within("the retry", retry.wait_for(|r| *r)).await.unwrap());
    tokio::time::pause();
    assert!(matches!(
        gate.arrived.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    tokio::time::resume();
    within("the second send", gate.arrived).await.unwrap();
    gate.release.send(()).unwrap();
    phone.all_sent().await;
    server.finish().await;
}

#[tokio::test]
async fn a_closed_membership_clears_the_waiting_answers() {
    for exchanges in [
        vec![
            on(STATUS, 200, AVAILABLE),
            on(SAVE, 404, error("not_found")),
        ],
        vec![on(STATUS, 200, NOT_AVAILABLE)],
        vec![on(STATUS, 200, r#"{"available":true}"#)],
    ] {
        let server = Server::start(exchanges);
        let phone = Phone::manual(&server.url, waiting).await;
        assert_eq!(
            within("sending", phone.service.flush()).await,
            Err(CoreError::Api(HttpErrorCode::NotFound))
        );
        assert_eq!(phone.membership().await, None);
        assert_eq!(phone.revisions().await, []);
        assert!(!*phone.service.watch_unsent().borrow());
        assert_eq!(phone.service.flush().await, Ok(()));
        server.finish().await;
    }
}

#[tokio::test]
async fn a_refused_account_keeps_its_answers_and_sends_them_once_available() {
    for (code, refusal) in [
        (
            "matching_unavailable",
            CoreError::Api(HttpErrorCode::MatchingUnavailable),
        ),
        ("forbidden", CoreError::Forbidden),
    ] {
        let server = Server::start(vec![
            on(STATUS, 200, AVAILABLE),
            on(SAVE, 403, error(code)),
            // Nothing is sent between the refusal and the next look at the access.
            on(STATUS, 200, AVAILABLE),
            on(MEMBERSHIP, 200, membership(ID)),
            on(SAVE, 200, SAVED).containing("\"revision\":2"),
        ]);
        let phone = Phone::manual(&server.url, waiting).await;
        assert_eq!(within("sending", phone.service.flush()).await, Err(refusal));
        phone
            .service
            .answer(uuid(ID), uuid(CARD), CardAnswer::Like, None)
            .await
            .unwrap();
        assert_eq!(
            within("sending again", phone.service.flush()).await,
            Err(CoreError::Api(HttpErrorCode::MatchingUnavailable))
        );
        assert_eq!(phone.revisions().await, [(2, 0)]);
        let access = within("the access", phone.service.access()).await.unwrap();
        assert!(access.status.unwrap().available);
        assert!(access.membership.is_some());
        within("sending at last", phone.service.flush())
            .await
            .unwrap();
        assert_eq!(phone.revisions().await, [(2, 2)]);
        server.finish().await;
    }
}

/// The loop itself stays alive while the account is refused and goes on when told.
#[tokio::test]
async fn the_sending_loop_stops_at_a_refusal_and_wakes_with_the_access() {
    let (refused, gate) = on(SAVE, 403, error("matching_unavailable")).gated();
    let server = Server::start(vec![
        on(STATUS, 200, AVAILABLE),
        refused,
        on(STATUS, 200, AVAILABLE),
        on(MEMBERSHIP, 200, membership(ID)),
        on(SAVE, 200, SAVED),
    ]);
    let phone = Phone::start(&server.url, waiting).await;
    within("the refused send", gate.arrived).await.unwrap();
    gate.release.send(()).unwrap();
    // Waits for the loop, which is the only sender until its refusal has come.
    assert_eq!(
        within("the refusal", phone.service.flush()).await,
        Err(CoreError::Api(HttpErrorCode::MatchingUnavailable))
    );
    assert!(!*phone.service.retry_started.borrow());
    within("the access", phone.service.access()).await.unwrap();
    phone.all_sent().await;
    server.finish().await;
}

#[tokio::test]
async fn an_older_refusal_does_not_stop_a_newer_admission() {
    let refused = error("matching_unavailable");
    for refused_save in [true, false] {
        let mut exchanges = Vec::new();
        let (late, gate) = if refused_save {
            exchanges.push(on(STATUS, 200, AVAILABLE));
            on(SAVE, 403, refused.clone()).gated()
        } else {
            on(STATUS, 403, refused.clone()).gated()
        };
        exchanges.extend([
            late,
            on(STATUS, 200, AVAILABLE),
            on(MEMBERSHIP, 200, membership(ID)),
        ]);
        if !refused_save {
            // The sender has not seen a status yet.
            exchanges.push(on(STATUS, 200, AVAILABLE));
        }
        exchanges.push(on(SAVE, 200, SAVED));
        let server = Server::start(exchanges);
        let phone = Phone::start(&server.url, waiting).await;
        within("the first send", gate.arrived).await.unwrap();
        within("the access", phone.service.access()).await.unwrap();
        gate.release.send(()).unwrap();
        // No other access is needed.
        phone.all_sent().await;
        server.finish().await;
    }
}

#[tokio::test]
async fn an_older_access_does_not_undo_a_newer_admission() {
    for by_join in [false, true] {
        let (late, gate) = on(STATUS, 200, LISTED_OFF).gated();
        let admission = if by_join {
            vec![on(JOIN, 200, joined(ID))]
        } else {
            vec![
                on(STATUS, 200, AVAILABLE),
                on(MEMBERSHIP, 200, membership(ID)),
            ]
        };
        let sending = [on(STATUS, 200, AVAILABLE), on(SAVE, 200, SAVED)];
        let server = Server::start([late].into_iter().chain(admission).chain(sending).collect());
        let phone = Phone::start(&server.url, a_member).await;
        let service = phone.service.clone();
        let older = tokio::spawn(async move { service.access().await.map(drop) });
        within("the older access", gate.arrived).await.unwrap();
        if by_join {
            let joined = phone.service.join(join_request());
            within("the join", joined).await.unwrap();
        } else {
            within("the access", phone.service.access()).await.unwrap();
        }
        gate.release.send(()).unwrap();
        // The join also overtakes what the older access read.
        let expected = if by_join {
            Err(CoreError::InvalidState)
        } else {
            Ok(())
        };
        assert_eq!(within("its answer", older).await.unwrap(), expected);
        phone
            .service
            .answer(uuid(ID), uuid(CARD), CardAnswer::Like, None)
            .await
            .unwrap();
        phone.all_sent().await;
        server.finish().await;
    }
}

#[tokio::test]
async fn joining_ends_a_refusal() {
    let server = Server::start(vec![
        on(STATUS, 200, NOT_AVAILABLE),
        on(JOIN, 200, joined(ID)),
        on(STATUS, 200, AVAILABLE),
        on(SAVE, 200, SAVED),
    ]);
    let phone = Phone::start(&server.url, a_member).await;
    within("the access", phone.service.access()).await.unwrap();
    within("the join", phone.service.join(join_request()))
        .await
        .unwrap();
    phone
        .service
        .answer(uuid(ID), uuid(CARD), CardAnswer::Like, None)
        .await
        .unwrap();
    phone.all_sent().await;
    server.finish().await;
}

/// Notes at the very moment of a wake whether the account is refused by then.
struct AtWake {
    service: Arc<TasteService<Fake>>,
    refused: std::sync::Mutex<Vec<bool>>,
}

impl std::task::Wake for AtWake {
    fn wake(self: Arc<Self>) {
        let refused = self.service.admission.load(Ordering::SeqCst) % 2 == 1;
        self.refused.lock().unwrap().push(refused);
    }
}

#[tokio::test]
async fn an_access_that_is_not_available_sends_nothing() {
    let answers = || {
        [
            vec![on(STATUS, 200, LISTED_OFF)],
            vec![
                on(STATUS, 200, AVAILABLE),
                on(MEMBERSHIP, 403, error("matching_unavailable")),
            ],
        ]
    };
    for exchanges in answers() {
        let mut first = vec![on(STATUS, 200, AVAILABLE), on(SAVE, 200, SAVED)];
        first.extend(exchanges);
        let server = Server::start(first);
        let phone = Phone::start(&server.url, waiting).await;
        phone.all_sent().await;
        // Waits until the loop has finished and sleeps. It isn't told of the next answer.
        within("the loop", phone.service.flush()).await.unwrap();
        let save = |s: &mut Store| s.save_taste_answer(ID, CARD, "pass", None);
        phone.store.run(save).await.unwrap();
        let access = within("the access", phone.service.access()).await.unwrap();
        assert!(!access.status.unwrap().available);
        assert_eq!(
            within("sending", phone.service.flush()).await,
            Err(CoreError::Api(HttpErrorCode::MatchingUnavailable))
        );
        assert_eq!(phone.revisions().await, [(2, 1)]);
        server.finish().await;
    }
    // The loop runs on another thread in the app, so the refusal must come before the wake.
    for exchanges in answers() {
        let server = Server::start(exchanges);
        let phone = Phone::manual(&server.url, waiting).await;
        let at_wake = Arc::new(AtWake {
            service: phone.service.clone(),
            refused: Default::default(),
        });
        let waker = std::task::Waker::from(at_wake.clone());
        let mut sleeping = std::pin::pin!(phone.service.wake.notified());
        assert!(
            sleeping
                .as_mut()
                .poll(&mut std::task::Context::from_waker(&waker))
                .is_pending()
        );
        within("the access", phone.service.access()).await.unwrap();
        assert!(
            at_wake
                .refused
                .lock()
                .unwrap()
                .iter()
                .all(|refused| *refused)
        );
        server.finish().await;
    }
}

#[tokio::test]
async fn only_an_explicit_answer_without_a_membership_clears_the_phone() {
    // Status and body of the answer, then: is the data kept, did the server give a status?
    // `answered` is `None` where the access fails: there is then no answer at all.
    for (status, body, kept, answered) in [
        (200, NOT_AVAILABLE.to_owned(), false, Some(true)),
        (200, LISTED_OFF.to_owned(), true, Some(true)),
        (404, String::new(), true, Some(false)),
        (500, error("internal"), true, None),
        (429, error("rate_limited"), true, None),
        (0, String::new(), true, None),
        (403, error("matching_unavailable"), true, Some(false)),
        (403, error("forbidden"), true, Some(false)),
    ] {
        let server = Server::start(vec![on(STATUS, status, body)]);
        let phone = Phone::start(&server.url, sent).await;
        let access = within("the access", phone.service.access()).await;
        assert_eq!(access.is_ok(), answered.is_some(), "{status}");
        if let Ok(access) = access {
            assert!(access.membership.is_none());
            assert_eq!(Some(access.status.is_some()), answered, "{status}");
            assert!(access.status.is_none_or(|s| !s.available), "{status}");
        }
        assert_eq!(phone.membership().await.is_some(), kept, "{status}");
        assert_eq!(phone.revisions().await.len(), usize::from(kept), "{status}");
        server.finish().await;
    }
}

#[tokio::test]
async fn a_refused_membership_read_is_not_available_and_can_still_leave() {
    let server = Server::start(vec![
        on(STATUS, 200, AVAILABLE),
        on(MEMBERSHIP, 403, error("matching_unavailable")),
    ]);
    let phone = Phone::start(&server.url, sent).await;
    let access = within("the access", phone.service.access()).await.unwrap();
    let status = access.status.unwrap();
    assert!(!status.available);
    assert_eq!(status.membership_id, Some(uuid(ID)));
    assert!(access.membership.is_none());
    assert_eq!(phone.revisions().await, [(1, 1)]);
    server.finish().await;
}

#[tokio::test]
async fn a_finished_join_wins_over_an_older_access() {
    // The access was asked first and answered last.
    let (status, gate) = on(STATUS, 200, NOT_AVAILABLE).gated();
    let server = Server::start(vec![status, on(JOIN, 200, joined(NEXT))]);
    let phone = Phone::start(&server.url, sent).await;
    let service = phone.service.clone();
    let access = tokio::spawn(async move { service.access().await.map(|_| ()) });
    within("the access", gate.arrived).await.unwrap();
    within("the join", phone.service.join(join_request()))
        .await
        .unwrap();
    gate.release.send(()).unwrap();
    assert_eq!(
        within("the late access", access).await.unwrap(),
        Err(CoreError::InvalidState)
    );
    assert_eq!(phone.membership().await.as_deref(), Some(NEXT));
    server.finish().await;

    // The access changed the phone while the join was on its way.
    let (join, gate) = on(JOIN, 200, joined(NEXT)).gated();
    let server = Server::start(vec![join, on(STATUS, 200, NOT_AVAILABLE)]);
    let phone = Phone::start(&server.url, sent).await;
    let service = phone.service.clone();
    let join = tokio::spawn(async move { service.join(join_request()).await.map(|_| ()) });
    within("the join", gate.arrived).await.unwrap();
    within("the access", phone.service.access()).await.unwrap();
    assert_eq!(phone.membership().await, None);
    gate.release.send(()).unwrap();
    assert_eq!(within("the late join", join).await.unwrap(), Ok(()));
    assert_eq!(phone.membership().await.as_deref(), Some(NEXT));
    server.finish().await;
}

#[tokio::test]
async fn two_reads_of_the_same_access_do_not_disturb_each_other() {
    let (first, gate) = on(STATUS, 200, LISTED_OFF).gated();
    let server = Server::start(vec![first, on(STATUS, 200, LISTED_OFF)]);
    let phone = Phone::start(&server.url, sent).await;
    let service = phone.service.clone();
    let first = tokio::spawn(async move { service.access().await.map(|_| ()) });
    within("the first read", gate.arrived).await.unwrap();
    within("the second read", phone.service.access())
        .await
        .unwrap();
    gate.release.send(()).unwrap();
    assert_eq!(within("the first answer", first).await.unwrap(), Ok(()));
    server.finish().await;
}

#[tokio::test]
async fn joined_without_a_membership_is_an_error_and_changes_nothing() {
    let body = r#"{"outcome":"joined","membership":null,"newest":null}"#;
    let server = Server::start(vec![on(JOIN, 200, body)]);
    let phone = Phone::start(&server.url, sent).await;
    let result = within("the join", phone.service.join(join_request())).await;
    assert_eq!(result.err(), Some(CoreError::Internal));
    assert_eq!(phone.membership().await.as_deref(), Some(ID));
    assert_eq!(phone.revisions().await, [(1, 1)]);
    server.finish().await;
}

#[tokio::test]
async fn an_answer_sent_while_the_answers_are_read_is_not_lost() {
    let (status, sending) = on(STATUS, 200, AVAILABLE).gated();
    // Read before the send: one answer is missing, the other one is the old one.
    let old = r#"{"answers":[{"card_id":"00000000-0000-0000-0000-000000000011","answer":"pass"}],"next_after":null}"#;
    let (read, reading) = on(
        "GET /v1/matching/membership/00000000-0000-0000-0000-000000000010/answers",
        200,
        old,
    )
    .gated();
    let saved = r#"{"results":[{"card_id":"00000000-0000-0000-0000-000000000011","status":"saved"},{"card_id":"00000000-0000-0000-0000-000000000012","status":"saved"}]}"#;
    let server = Server::start(vec![status, read, on(SAVE, 200, saved)]);
    let phone = Phone::start(&server.url, |s| {
        waiting(s)?;
        s.save_taste_answer(ID, OTHER_CARD, "like", None)
    })
    .await;
    within("the send", sending.arrived).await.unwrap();
    let service = phone.service.clone();
    let answers = tokio::spawn(async move { service.answers(uuid(ID)).await });
    within("the read", reading.arrived).await.unwrap();
    sending.release.send(()).unwrap();
    phone.all_sent().await;
    reading.release.send(()).unwrap();
    let answers = within("the answers", answers).await.unwrap().unwrap();
    let answers: Vec<_> = answers.iter().map(|a| (a.card_id, a.answer)).collect();
    assert!(
        answers
            == [
                (uuid(CARD), CardAnswer::Like),
                (uuid(OTHER_CARD), CardAnswer::Like)
            ]
    );
    server.finish().await;
}

#[tokio::test]
async fn offline_deck_and_answers_come_from_the_phone() {
    fn a_member_with_a_deck(store: &mut Store) -> Result<(), StorageError> {
        a_member(store)?;
        let card = format!(r#"{{"id":"{CARD}","position":1,"description":"d","picture":"p"}}"#);
        store.save_taste_cards(ID, &[(CARD.into(), 1, card)])
    }
    // Nothing listens on the port once the listener is dropped.
    let url = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let phone = Phone::manual(&url, a_member_with_a_deck).await;
    let (id, card) = (uuid(ID), uuid(CARD));
    let answer = phone.service.answer(id, card, CardAnswer::Like, None);
    within("the answer", answer).await.unwrap();
    let deck = within("the deck", phone.service.deck(id)).await.unwrap();
    assert_eq!(deck[0].id, card);
    let answers = within("the answers", phone.service.answers(id))
        .await
        .unwrap();
    assert!(answers.len() == 1 && answers[0].answer == CardAnswer::Like);
    let access = within("the access", phone.service.access()).await;
    assert_eq!(access.err(), Some(CoreError::Network));
}

#[tokio::test]
async fn a_closed_area_carries_what_can_be_left_and_reported() {
    let body =
        format!(r#"{{"available":false,"membership_id":"{ID}","introduction_id":"{OTHER_CARD}"}}"#);
    let server = Server::start(vec![on(STATUS, 200, body)]);
    let phone = Phone::manual(&server.url, a_member).await;
    let access = within("the access", phone.service.access()).await.unwrap();
    let status = access.status.unwrap();
    assert!(!status.available && access.membership.is_none());
    assert_eq!(status.membership_id, Some(uuid(ID)));
    assert_eq!(status.introduction_id, Some(uuid(OTHER_CARD)));
    server.finish().await;
}

#[tokio::test]
async fn closing_the_service_cuts_off_a_running_picture_download() {
    let (picture, gate) = on(PICTURE, 200, JPEG).gated();
    let server = Server::start(vec![picture]);
    let phone = Phone::manual(&server.url, a_member).await;
    let hash = relay_network::taste::picture_hash(JPEG);
    let download = phone.picture(&hash);
    within("the download", gate.arrived).await.unwrap();
    phone.service.close();
    assert_eq!(
        within("the end of the download", download).await.unwrap(),
        Err(CoreError::InvalidState)
    );
    assert!(!phone.has_picture(&hash).await);
    gate.release.send(()).unwrap();
    server.finish().await;
}

#[tokio::test]
async fn wrong_picture_hash_is_never_cached() {
    let server = Server::start(vec![on(PICTURE, 200, JPEG)]);
    let phone = Phone::start(&server.url, a_member).await;
    let hash = "0".repeat(64);
    let result = within("the picture", phone.service.picture(hash.clone())).await;
    assert!(result.is_err());
    assert!(!phone.has_picture(&hash).await);
    server.finish().await;
}

#[tokio::test]
async fn picture_refusal_retries_once_without_signing_out() {
    let server = Server::start(vec![
        on(PICTURE, 401, error("unauthorized")),
        on(PICTURE, 401, error("unauthorized")),
    ]);
    let phone = Phone::start(&server.url, a_member).await;
    let result = within("the picture", phone.service.picture("0".repeat(64))).await;
    assert_eq!(result, Err(CoreError::Api(HttpErrorCode::Unauthorized)));
    assert!(phone.account.whoami().await.is_ok());
    server.finish().await;
}

#[tokio::test]
async fn session_change_during_picture_download_refuses_the_save() {
    let (picture, gate) = on(PICTURE, 200, JPEG).gated();
    let server = Server::start(vec![picture]);
    let phone = Phone::start(&server.url, a_member).await;
    let hash = relay_network::taste::picture_hash(JPEG);
    let task = phone.picture(&hash);
    within("the download", gate.arrived).await.unwrap();
    phone.account.logout().await.unwrap();
    gate.release.send(()).unwrap();
    assert_eq!(
        within("the picture", task).await.unwrap(),
        Err(CoreError::NotSignedIn)
    );
    assert!(!phone.has_picture(&hash).await);
    server.finish().await;
}

#[tokio::test]
async fn leaving_during_picture_download_does_not_save_it() {
    let (picture, gate) = on(PICTURE, 200, JPEG).gated();
    let server = Server::start(vec![
        picture,
        on("DELETE /v1/matching/membership/", 204, ""),
    ]);
    let phone = Phone::start(&server.url, a_member).await;
    let hash = relay_network::taste::picture_hash(JPEG);
    let task = phone.picture(&hash);
    within("the download", gate.arrived).await.unwrap();
    within("leaving", phone.service.leave(uuid(ID)))
        .await
        .unwrap();
    gate.release.send(()).unwrap();
    assert!(within("the picture", task).await.unwrap().is_err());
    assert!(!phone.has_picture(&hash).await);
    server.finish().await;
}

#[tokio::test]
async fn a_picture_that_waited_for_its_place_is_not_asked_for_after_signing_out() {
    let (first, one) = on(PICTURE, 200, JPEG).gated();
    let (second, two) = on(PICTURE, 200, JPEG).gated();
    let server = Server::start(vec![first, second]);
    let phone = Phone::start(&server.url, a_member).await;
    let hash = relay_network::taste::picture_hash(JPEG);
    let running = [phone.picture(&hash), phone.picture(&hash)];
    within("the first download", one.arrived).await.unwrap();
    within("the second download", two.arrived).await.unwrap();
    let third = phone.picture(&hash);
    let mut asked = phone.service.places_asked.subscribe();
    drop(
        within("the third picture", asked.wait_for(|asked| *asked == 3))
            .await
            .unwrap(),
    );
    phone.account.logout().await.unwrap();
    one.release.send(()).unwrap();
    two.release.send(()).unwrap();
    for task in running.into_iter().chain([third]) {
        assert_eq!(
            within("a picture", task).await.unwrap(),
            Err(CoreError::NotSignedIn)
        );
    }
    assert!(!phone.has_picture(&hash).await);
    // The server saw two requests only.
    server.finish().await;
}

/// The local part of a sign-out can take a while, and the session is still there meanwhile.
#[tokio::test]
async fn nothing_starts_or_counts_once_the_sign_out_has_begun() {
    let waiting_reply = r#"{"introduction":null,"reason":"waiting"}"#;
    let (exchange, gate) = on("GET /v1/matching/introduction ", 200, waiting_reply).gated();
    let server = Server::start(vec![exchange]);
    let dir = tempfile::tempdir().unwrap();
    let (begun, mut began) = tokio::sync::mpsc::unbounded_channel();
    let (go_on, hold) = mpsc::channel::<()>();
    let hold = std::sync::Mutex::new(hold);
    let app = App::start_hooked(
        dir.path(),
        Some(Arc::new(move |step| {
            if step == SignOutStep::BeforeCommit {
                let _ = begun.send(());
                let _ = hold.lock().unwrap().recv_timeout(Duration::from_secs(10));
            }
            Ok(())
        })),
    );
    app.account.restore(stored("refresh")).await.unwrap();
    let store = app.open().await.store.clone();
    let service = TasteService::new(
        ApiClient::new(server.url.clone()).unwrap(),
        app.account.clone(),
        store,
        stored("").user_id,
        CancellationToken::new(),
        drop,
    )
    .await
    .unwrap();
    let running = service.clone();
    let running = tokio::spawn(async move { running.introduction().await.map(|_| ()) });
    within("the request", gate.arrived).await.unwrap();
    let account = app.account.clone();
    let leaving = tokio::spawn(async move { account.logout().await });
    within("the sign-out", began.recv()).await.unwrap();

    gate.release.send(()).unwrap();
    let late = within("the late answer", running).await.unwrap();
    assert_eq!(late, Err(CoreError::NotSignedIn));
    let new = within("a new request", service.introduction()).await;
    assert_eq!(new.err(), Some(CoreError::NotSignedIn));

    go_on.send(()).unwrap();
    within("the end of the sign-out", leaving)
        .await
        .unwrap()
        .unwrap();
    server.finish().await;
}

/// Runs one operation and drops its value: only the result matters here.
async fn run(service: &TasteService<Fake>, operation: usize) -> Result<(), CoreError> {
    let id = uuid(ID);
    let generation = 1;
    match operation {
        0 => service.access().await.map(drop),
        1 => service.join(join_request()).await.map(drop),
        2 => {
            let profile = profile();
            let body = ProfileRequest {
                generation,
                profile,
            };
            service.profile(id, body).await.map(drop)
        }
        3 => {
            let paused = true;
            let body = PausedRequest { generation, paused };
            service.paused(id, body).await.map(drop)
        }
        4 => {
            let introductions = true;
            let body = IntroductionsRequest {
                generation,
                introductions,
            };
            service.introductions(id, body).await.map(drop)
        }
        5 => service.leave(id).await,
        6 => service.deck(id).await.map(drop),
        7 => service.answers(id).await.map(drop),
        8 => service.introduction().await.map(drop),
        9 => {
            let reply = Reply::NotNow;
            service.reply(id, ReplyRequest { reply }).await.map(drop)
        }
        _ => {
            let reason = ReportReason::Other;
            service.report(id, ReportRequest { reason }).await
        }
    }
}

/// A valid answer of the server to each operation of [`run`].
fn valid_answers() -> [(&'static str, u16, String); 11] {
    let change = "PUT /v1/matching/membership/";
    [
        (STATUS, 200, NOT_AVAILABLE.into()),
        (JOIN, 200, joined(NEXT)),
        (change, 200, member(ID)),
        (change, 200, member(ID)),
        (change, 200, member(ID)),
        ("DELETE /v1/matching/membership/", 204, String::new()),
        (
            "GET /v1/matching/membership/",
            200,
            format!(
                r#"{{"cards":[{{"id":"{CARD}","position":1,"description":"d","picture":"00"}}],"next_after":null}}"#
            ),
        ),
        (
            "GET /v1/matching/membership/",
            200,
            format!(r#"{{"answers":[{{"card_id":"{CARD}","answer":"pass"}}],"next_after":null}}"#),
        ),
        (
            "GET /v1/matching/introduction ",
            200,
            r#"{"introduction":null,"reason":"waiting"}"#.into(),
        ),
        (
            "PUT /v1/matching/introductions/",
            200,
            r#"{"matched":false,"conversation_id":null}"#.into(),
        ),
        ("POST /v1/matching/introductions/", 204, String::new()),
    ]
}

#[tokio::test]
async fn responses_from_an_old_session_are_not_returned() {
    for (operation, (request, status, body)) in valid_answers().into_iter().enumerate() {
        // The answer is good as long as the session is the same.
        let server = Server::start(vec![on(request, status, body.clone())]);
        let phone = Phone::start(&server.url, sent).await;
        let result = within("the operation", run(&phone.service, operation)).await;
        assert_eq!(result, Ok(()), "{operation}");
        server.finish().await;

        for other_session in [false, true] {
            let (exchange, gate) = on(request, status, body.clone()).gated();
            let server = Server::start(vec![exchange]);
            let phone = Phone::start(&server.url, sent).await;
            let service = phone.service.clone();
            let task = tokio::spawn(async move { run(&service, operation).await });
            within("the request", gate.arrived).await.unwrap();
            if other_session {
                phone.account.restore(next_session()).await.unwrap();
            } else {
                phone.account.logout().await.unwrap();
            }
            gate.release.send(()).unwrap();
            assert_eq!(
                within("the late answer", task).await.unwrap(),
                Err(CoreError::NotSignedIn),
                "{operation}"
            );
            // Nothing was written: joining, leaving and reading the deck would.
            assert_eq!(phone.membership().await.as_deref(), Some(ID), "{operation}");
            assert_eq!(phone.revisions().await, [(1, 1)], "{operation}");
            let cards = phone.store.run(|s| s.taste_cards(ID)).await.unwrap();
            assert!(cards.is_empty(), "{operation}");
            server.finish().await;
        }
    }
}

#[tokio::test]
async fn the_next_session_starts_without_the_data_of_the_last_one() {
    let phone = Phone::start("http://127.0.0.1:9", sent).await;
    phone.account.restore(next_session()).await.unwrap();
    let next = TasteService::new(
        ApiClient::new("http://127.0.0.1:9".into()).unwrap(),
        phone.account.clone(),
        phone.store.clone(),
        stored("").user_id,
        CancellationToken::new(),
        drop,
    )
    .await
    .unwrap();
    assert!(!*next.watch_unsent().borrow());
    assert_eq!(phone.membership().await, None);
    assert_eq!(phone.revisions().await, []);
}

#[tokio::test]
async fn leaving_something_already_gone_clears_the_phone() {
    let leave = "DELETE /v1/matching/membership/";
    let server = Server::start(vec![
        on(leave, 500, error("internal")),
        on(leave, 404, error("not_found")),
        on(leave, 204, ""),
    ]);
    let phone = Phone::start(&server.url, sent).await;
    assert_eq!(
        within("a failed leave", phone.service.leave(uuid(ID))).await,
        Err(CoreError::Api(HttpErrorCode::Internal))
    );
    assert_eq!(phone.membership().await.as_deref(), Some(ID));
    // Gone on the server, then also on this phone.
    for _ in 0..2 {
        let left = within("leaving", phone.service.leave(uuid(ID))).await;
        assert_eq!(left, Ok(()));
        assert_eq!(phone.membership().await, None);
        assert_eq!(phone.revisions().await, []);
    }
    server.finish().await;
}

#[tokio::test]
async fn a_change_that_is_answered_after_leaving_is_refused() {
    // Profile, paused and introductions.
    for operation in 2..5 {
        let (change, gate) = on("PUT /v1/matching/membership/", 200, member(ID)).gated();
        let server = Server::start(vec![change, on("DELETE /v1/matching/membership/", 204, "")]);
        let phone = Phone::start(&server.url, sent).await;
        let service = phone.service.clone();
        let task = tokio::spawn(async move { run(&service, operation).await });
        within("the change", gate.arrived).await.unwrap();
        within("leaving", phone.service.leave(uuid(ID)))
            .await
            .unwrap();
        gate.release.send(()).unwrap();
        assert_eq!(
            within("the late answer", task).await.unwrap(),
            Err(CoreError::InvalidState),
            "{operation}"
        );
        server.finish().await;
    }
}

#[test]
fn stopping_the_engine_ends_the_sending_loop() {
    // In the middle of a request, and while there is nothing to do.
    for in_flight in [true, false] {
        let (status, gate) = on(STATUS, 200, AVAILABLE).gated();
        let Gate { arrived, release } = gate;
        let exchanges = if in_flight { vec![status] } else { vec![] };
        let server = Server::start(exchanges);
        let engine = engine();
        let (ended, end) = mpsc::channel();
        let (runner, url) = (engine.clone(), server.url.clone());
        let phone = on_engine(&engine, async move {
            let cancel = runner.cancellation_token().unwrap();
            let prepare = if in_flight { waiting } else { a_member };
            let phone = Phone::tracked(&url, prepare, cancel, |task| {
                drop(runner.spawn(async move {
                    task.await;
                    let _ = ended.send(());
                }));
            })
            .await;
            if in_flight {
                within("the request", arrived).await.unwrap();
            }
            phone
        });
        // The answer never comes. Only cancellation ends the loop this early: the request
        // may take ten seconds, and the shutdown would wait a minute for the loop.
        let (stopped, stop) = mpsc::channel();
        let stopping = engine.clone();
        std::thread::spawn(move || {
            let _ = stopped.send(stopping.shutdown_with_timeout(Duration::from_secs(60)));
        });
        stop.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        // It returned by itself and was not aborted.
        end.try_recv().unwrap();
        drop(release);
        drop(server.thread.join().unwrap());
        drop(phone);
    }
}

/// The refresh token can be used once, so its answer must arrive (`CE-042`).
#[tokio::test]
async fn stopping_the_engine_finishes_a_refresh_that_has_begun() {
    let server = Server::start(vec![on(
        "GET /v1/matching/introduction ",
        401,
        error("unauthorized"),
    )]);
    let phone = Phone::start(&server.url, a_member).await;
    let (mut refreshing, release) = phone.fake.gate_refresh();
    let mut events = phone.account.session_stream();
    events.borrow_and_update();
    let service = phone.service.clone();
    let task = tokio::spawn(async move { service.introduction().await.map(|_| ()) });
    within("the refresh", refreshing.recv()).await.unwrap();
    phone.cancel.cancel();
    release.send(()).unwrap();
    assert_eq!(
        within("the request", task).await.unwrap(),
        Err(CoreError::InvalidState)
    );
    assert!(events.has_changed().unwrap());
    assert!(phone.account.whoami().await.is_ok());
    server.finish().await;
}
