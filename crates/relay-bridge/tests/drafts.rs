//! Unsent text through the exported calls of the bridge (ADR-061).
#![allow(clippy::unwrap_used, clippy::panic)]

use relay_bridge::api::{
    BridgeError,
    account::{StoredSession, account_logout, account_restore, account_whoami},
    chat::{chat_configure, chat_pending},
    draft::{DraftSaveResult, DraftSendKind, DraftSendResult, draft_open, draft_save, draft_send},
};
use relay_core::{EngineConfig, EngineRuntime};
use std::{
    fmt::Debug,
    future::Future,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

const CHAT: &str = "00000000-0000-0000-0000-000000000010";
const LIMIT: Duration = Duration::from_secs(20);

/// Every test uses the one engine of this process, so they take turns.
static ONE_ENGINE: Mutex<()> = Mutex::new(());

/// Runs `test` on a runtime of its own. A deadlock fails it: a dropped runtime would wait
/// for a hanging store thread, so it is left behind instead.
fn run<T>(test: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let done = runtime.block_on(async { tokio::time::timeout(LIMIT, test).await });
    runtime.shutdown_background();
    done.unwrap_or_else(|_| panic!("the test hangs"))
}

/// Renews every token, lets a device go and knows nothing else.
fn answer(stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(&stream);
    let (mut request, mut length) = (String::new(), 0);
    reader.read_line(&mut request)?;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        if header.trim().is_empty() {
            break;
        }
        if let Some(value) = header.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    reader.read_exact(&mut vec![0; length])?;
    let (status, body) = if request.starts_with("POST /v1/auth/refresh ") {
        let tokens = r#"{"access_token":"access","refresh_token":"replacement","access_expires_at":"2099-01-01T00:00:00Z"}"#;
        ("200 OK", tokens)
    } else if request.starts_with("DELETE /v1/devices/") {
        ("204 No Content", "")
    } else {
        ("404 Not Found", "")
    };
    let length = body.len();
    write!(
        &stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
}

/// The app on one phone with its server. Dropping it stops the engine.
struct World {
    engine: Arc<EngineRuntime>,
    address: SocketAddr,
    stopped: Arc<AtomicBool>,
    server: Option<JoinHandle<()>>,
    folder: PathBuf,
    _turn: MutexGuard<'static, ()>,
}

fn start(address: SocketAddr) -> Arc<EngineRuntime> {
    EngineRuntime::start(EngineConfig {
        server_url: format!("http://{address}"),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap()
}

impl World {
    fn new(name: &str) -> Self {
        let turn = ONE_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let server = std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::spawn(move || answer(stream));
            }
        });
        let folder =
            std::env::temp_dir().join(format!("relay-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self {
            engine: start(address),
            address,
            stopped,
            server: Some(server),
            folder,
            _turn: turn,
        }
    }

    /// Signed in, with the chats open.
    fn signed_in(name: &str) -> Self {
        let world = Self::new(name);
        run(async {
            world.configure().await;
            sign_in(3).await;
            assert!(queued().await.is_empty());
        });
        world
    }

    async fn configure(&self) {
        let folder = self.folder.to_string_lossy().into_owned();
        chat_configure(folder, vec![9; 32]).await.unwrap();
    }

    /// From now on the database can't be opened, until the next `configure`.
    async fn break_storage(&self) {
        let file = self.folder.join("a-file");
        std::fs::write(&file, "").unwrap();
        let folder = file.join("folder").to_string_lossy().into_owned();
        chat_configure(folder, vec![9; 32]).await.unwrap();
    }

    fn stop(&self) {
        self.engine.shutdown().unwrap();
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.engine.shutdown();
        self.stopped.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn session_id(n: u8) -> String {
    format!("00000000-0000-0000-0000-{n:012}")
}

async fn sign_in(session: u8) {
    let stored = StoredSession {
        user_id: session_id(1),
        device_id: session_id(2),
        session_id: session_id(session),
        refresh_token: "first".into(),
    };
    account_restore(stored).await.unwrap();
}

async fn save(ticket: u64, text: &str) -> Result<DraftSaveResult, BridgeError> {
    draft_save(CHAT.into(), ticket, text.into(), false).await
}

async fn send(ticket: u64, id: &str, text: &str) -> Result<DraftSendResult, BridgeError> {
    draft_send(CHAT.into(), ticket, id.into(), text.into()).await
}

/// The stored text, which a new owner is handed.
async fn stored_text() -> String {
    draft_open(CHAT.into()).await.unwrap().text
}

async fn queued() -> Vec<(String, String)> {
    let rows = chat_pending(CHAT.into()).await.unwrap();
    rows.into_iter()
        .map(|row| (row.client_message_id, row.body))
        .collect()
}

/// A call that waits for a disk that hangs, on a thread of its own.
struct Hanging<T> {
    release: mpsc::Sender<()>,
    answer: mpsc::Receiver<T>,
}

impl<T: Send + 'static> Hanging<T> {
    /// Returns once `call` has its chat service and waits for the store. The only thread
    /// its runtime has for disk work is taken.
    fn start(world: &World, call: impl Future<Output = T> + Send + 'static) -> Self {
        let engine = world.engine.clone();
        let (release, released) = mpsc::channel::<()>();
        let (answered, answer) = mpsc::channel();
        let (waits, waiting) = mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .max_blocking_threads(1)
                .build()
                .unwrap();
            runtime.block_on(async {
                tokio::task::spawn_blocking(move || released.recv());
                let mut call = std::pin::pin!(call);
                // The lock on the chats is fair and `call` asks first, so it has its
                // service when the second round is through.
                let rounds = async {
                    for _ in 0..3 {
                        engine.chat().await.unwrap();
                        tokio::task::yield_now().await;
                    }
                };
                tokio::select! {
                    biased;
                    _ = &mut call => panic!("the call did not wait for the disk"),
                    () = rounds => {}
                }
                waits.send(()).unwrap();
                let _ = answered.send(call.await);
            });
            runtime.shutdown_background();
        });
        waiting.recv_timeout(LIMIT).unwrap();
        Self { release, answer }
    }

    fn release(&self) {
        self.release.send(()).unwrap();
    }

    fn answer(&self) -> T {
        self.answer.recv_timeout(LIMIT).unwrap()
    }
}

#[test]
fn a_draft_is_opened_saved_and_sent() {
    let _world = World::signed_in("draft");
    run(async {
        let old = draft_open(CHAT.into()).await.unwrap();
        assert_eq!(old.text, "");
        assert_eq!(save(old.ticket, " one\n").await, Ok(DraftSaveResult::Saved));
        let long = "x".repeat(65_537);
        assert_eq!(save(old.ticket, &long).await, Ok(DraftSaveResult::TooLong));

        let new = draft_open(CHAT.into()).await.unwrap();
        assert_eq!((new.text.as_str(), &new.send_id), (" one\n", &old.send_id));
        assert_eq!(save(old.ticket, "x").await, Ok(DraftSaveResult::Replaced));
        let late = send(old.ticket, &old.send_id, "x").await.unwrap();
        assert_eq!(late, DraftSendKind::Replaced.into());
        for unfit in [" \n", &"x".repeat(8193)] {
            let refused = send(new.ticket, &new.send_id, unfit).await.unwrap();
            assert_eq!(refused, DraftSendKind::NotAccepted.into());
        }
        assert!(queued().await.is_empty());

        let sent = send(new.ticket, &new.send_id, " one\n").await.unwrap();
        assert_eq!((sent.kind, sent.draft_kept), (DraftSendKind::Sent, false));
        assert_ne!(sent.send_id.as_ref(), Some(&new.send_id));
        // The repeat of a send that was stored is the same message.
        let again = send(new.ticket, &new.send_id, " one\n").await.unwrap();
        assert_eq!(again.kind, DraftSendKind::Sent);
        assert_eq!(queued().await, [(new.send_id, "one".to_owned())]);
        assert_eq!(stored_text().await, "");
    });
}

/// After the call failed on its way to the owner a save is safe, because no repeat of the
/// send is due. As "no answer" it would be: the repeat of "one" would remove "one two".
#[test]
fn a_send_that_never_reached_the_owner_says_so() {
    let world = World::signed_in("not-reached");
    run(async {
        let first = draft_open(CHAT.into()).await.unwrap();
        world.break_storage().await;
        let lost = send(first.ticket, &first.send_id, "one").await;
        assert_eq!(lost, Ok(DraftSendKind::NotReached.into()));
        assert_eq!(save(first.ticket, "one").await.unwrap_err().code, "storage");

        world.configure().await;
        assert_eq!(
            save(first.ticket, "one two").await,
            Ok(DraftSaveResult::NotOpen)
        );
        let second = draft_open(CHAT.into()).await.unwrap();
        assert_eq!(
            save(second.ticket, "one two").await,
            Ok(DraftSaveResult::Saved)
        );
        assert_eq!(stored_text().await, "one two");
        assert!(queued().await.is_empty());
    });
}

/// The engine stops while the send is under way. That is an error and no certain answer,
/// and the repeat as the first command after the next `open` sends the text once.
#[test]
fn a_send_cut_off_by_the_engine_stop_has_no_answer_and_is_repeated_once() {
    let world = World::signed_in("cut-off");
    let first = run(async {
        let first = draft_open(CHAT.into()).await.unwrap();
        assert_eq!(save(first.ticket, "one").await, Ok(DraftSaveResult::Saved));
        first
    });
    let (ticket, id) = (first.ticket, first.send_id.clone());
    let sending = Hanging::start(&world, async move { send(ticket, &id, "one").await });
    world.stop();
    assert_eq!(sending.answer().unwrap_err().code, "invalid_input");
    sending.release();

    start(world.address);
    run(async {
        let unconfigured = send(first.ticket, &first.send_id, "one").await;
        assert_eq!(unconfigured.unwrap_err().code, "chat_not_configured");
        world.configure().await;
        let signed_out = send(first.ticket, &first.send_id, "one").await;
        assert_eq!(signed_out, Ok(DraftSendKind::NotReached.into()));
        sign_in(3).await;
        let unopened = send(first.ticket, &first.send_id, "one").await;
        assert_eq!(unopened, Ok(DraftSendKind::NotOpen.into()));

        let second = draft_open(CHAT.into()).await.unwrap();
        assert_eq!(second.text, "one");
        let sent = send(second.ticket, &first.send_id, "one").await.unwrap();
        assert_eq!((sent.kind, sent.draft_kept), (DraftSendKind::Sent, false));
        assert_eq!(queued().await, [(first.send_id, "one".to_owned())]);
        assert_eq!(stored_text().await, "");
    });
}

#[test]
fn a_hanging_save_does_not_hold_up_a_sign_out_or_its_local_step() {
    let world = World::signed_in("hanging-save");
    let ticket = run(async {
        let ticket = draft_open(CHAT.into()).await.unwrap().ticket;
        assert_eq!(save(ticket, "kept").await, Ok(DraftSaveResult::Saved));
        ticket
    });
    let saving = Hanging::start(&world, async move { save(ticket, "late").await });
    run(async {
        account_logout(session_id(3)).await.unwrap();
        assert_eq!(account_whoami().await.unwrap_err().code, "not_signed_in");
    });
    saving.release();
    assert_eq!(saving.answer(), Ok(DraftSaveResult::SessionEnded));
    // The same session comes back, as after an app that ended before it cleared the
    // credentials. Without the local step its draft would still be there.
    run(async {
        sign_in(3).await;
        assert_eq!(stored_text().await, "");
    });
}

/// The call of an app side that is gone may still wait when the next session begins.
#[test]
fn a_late_sign_out_for_an_ended_session_leaves_the_next_one_alone() {
    let _world = World::signed_in("late-sign-out");
    run(async {
        sign_in(4).await;
        let ticket = draft_open(CHAT.into()).await.unwrap().ticket;
        assert_eq!(save(ticket, "next").await, Ok(DraftSaveResult::Saved));

        let late = account_logout(session_id(3)).await;
        assert_eq!(late.unwrap_err().code, "not_signed_in");
        assert_eq!(account_whoami().await.unwrap().session_id, session_id(4));
        assert_eq!(stored_text().await, "next");

        account_logout(session_id(4)).await.unwrap();
        assert_eq!(account_whoami().await.unwrap_err().code, "not_signed_in");
        // Ended already, so there is nothing left to do.
        account_logout(session_id(4)).await.unwrap();
    });
}

/// Every call, also each one that fails (`SEC-001`, ADR-068).
#[test]
fn no_debug_output_and_no_error_holds_text() {
    const MARKER: &str = "marker-in-the-text";
    /// Keeps what a log could show of one answer.
    fn seen<T: Debug>(all: &mut Vec<String>, answer: Result<T, BridgeError>) -> Option<String> {
        all.push(format!("{answer:?}"));
        let error = answer.err()?;
        all.push(error.to_string());
        Some(error.code)
    }
    /// The three calls; returns their error codes.
    async fn call(
        all: &mut Vec<String>,
        chat: &str,
        ticket: u64,
        id: &str,
        text: &str,
    ) -> [Option<String>; 3] {
        let saved = draft_save(chat.into(), ticket, text.into(), true).await;
        let sent = draft_send(chat.into(), ticket, id.into(), text.into()).await;
        [
            seen(all, draft_open(chat.into()).await),
            seen(all, saved),
            seen(all, sent),
        ]
    }
    let codes = |open: &str, save: &str, send: Option<&str>| {
        [Some(open.into()), Some(save.into()), send.map(String::from)]
    };

    let world = World::new("marker");
    let mut all = Vec::new();
    run(async {
        let all = &mut all;
        let id = session_id(9);
        let unconfigured = "chat_not_configured";
        let failed = call(all, CHAT, 1, &id, MARKER).await;
        assert_eq!(
            failed,
            codes(unconfigured, unconfigured, Some(unconfigured))
        );
        world.configure().await;
        let failed = call(all, CHAT, 1, &id, MARKER).await;
        assert_eq!(failed, codes("not_signed_in", "not_signed_in", None));
        sign_in(3).await;
        let invalid = "invalid_input";
        let failed = call(all, MARKER, 1, MARKER, MARKER).await;
        assert_eq!(failed, codes(invalid, invalid, Some(invalid)));

        let owner = draft_open(CHAT.into()).await.unwrap();
        for text in [MARKER.repeat(5000), MARKER.repeat(500), MARKER.into()] {
            assert_eq!(seen(all, save(owner.ticket, &text).await), None);
            let sent = send(owner.ticket, &owner.send_id, &text).await;
            assert_eq!(seen(all, sent), None);
        }
        let owner = draft_open(CHAT.into()).await.unwrap();
        assert_eq!(seen(all, save(owner.ticket, MARKER).await), None);
        let opened = draft_open(CHAT.into()).await.unwrap();
        assert_eq!(opened.text, MARKER);
        assert_eq!(seen(all, Ok(opened)), None);
        // With a ticket that is no longer good.
        assert_eq!(call(all, CHAT, 1, &id, MARKER).await, [None, None, None]);
        world.break_storage().await;
        let failed = call(all, CHAT, 1, &id, MARKER).await;
        assert_eq!(failed, codes("storage", "storage", None));
    });
    world.stop();
    run(async {
        let failed = call(&mut all, CHAT, 1, &session_id(9), MARKER).await;
        assert_eq!(failed, codes("invalid_input", "invalid_input", None));
    });
    let shown: Vec<_> = all.iter().filter(|text| text.contains(MARKER)).collect();
    assert!(shown.is_empty(), "text is shown in {shown:?}");
}
