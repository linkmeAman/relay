#![allow(clippy::unwrap_used)]
//! D1 device defect: sign-out followed by a new login in the same process must
//! start and connect chat sync. The journeys use the production engine, account
//! and chat activation against a loopback fake server with a real WebSocket
//! endpoint (CE-043, CE-047, PRO-020).
use relay_core::{
    CoreError, EngineConfig, EngineRuntime, EngineState, chat::sync_driver::SyncState,
};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

const WS_LIVE: usize = 0;
const WS_CLOSE_4002: usize = 1;
const WS_REJECT_401: usize = 2;

#[derive(Clone)]
struct Server {
    url: String,
    ws: Arc<AtomicUsize>,
    ws_mode: Arc<AtomicUsize>,
    refresh_401: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

fn respond(stream: &mut std::net::TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

/// SHA-1 of `data`, only for the WebSocket accept key of this fake server.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(v);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Writes one unmasked server frame.
fn write_frame(
    stream: &mut std::net::TcpStream,
    opcode: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    let mut frame = vec![0x80 | opcode];
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    stream.write_all(&frame)
}

/// Reads one (masked) client frame: its opcode and unmasked payload.
fn read_frame(stream: &mut std::net::TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head)?;
    let mut len = u64::from(head[1] & 0x7F);
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext)?;
        len = u64::from(u16::from_be_bytes(ext));
    } else if len == 127 {
        let mut ext = [0u8; 8];
        stream.read_exact(&mut ext)?;
        len = u64::from_be_bytes(ext);
    }
    let mut mask = [0u8; 4];
    if head[1] & 0x80 != 0 {
        stream.read_exact(&mut mask)?;
    }
    let mut payload = vec![0u8; len as usize];
    stream.read_exact(&mut payload)?;
    for (i, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[i % 4];
    }
    Ok((head[0] & 0x0F, payload))
}

/// Accepts one `/v1/ws` upgrade. `WS_CLOSE_4002` closes at once with 4002;
/// otherwise every `sync.hello` gets `sync.caught_up` and pings get pongs.
fn serve_ws(mut stream: std::net::TcpStream, mode: usize) {
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while !request.ends_with(b"\r\n\r\n") {
        if stream.read_exact(&mut byte).is_err() {
            return;
        }
        request.push(byte[0]);
    }
    let request = String::from_utf8_lossy(&request).to_string();
    let Some(key) = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("sec-websocket-key")
            .then(|| value.trim().to_string())
    }) else {
        return;
    };
    let accept = base64(&sha1(
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ));
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    if mode == WS_CLOSE_4002 {
        let mut payload = 4002u16.to_be_bytes().to_vec();
        payload.extend_from_slice(b"session_revoked");
        let _ = write_frame(&mut stream, 0x8, &payload);
        while read_frame(&mut stream).is_ok() {}
        return;
    }
    while let Ok((opcode, payload)) = read_frame(&mut stream) {
        let (reply_opcode, reply) = match opcode {
            0x1 if String::from_utf8_lossy(&payload).contains("sync.hello") => (
                0x1,
                br#"{"version":1,"type":"sync.caught_up","payload":{"head":0}}"#.to_vec(),
            ),
            0x8 => {
                let _ = write_frame(&mut stream, 0x8, &payload);
                return;
            }
            0x9 => (0xA, payload),
            _ => continue,
        };
        if write_frame(&mut stream, reply_opcode, &reply).is_err() {
            return;
        }
    }
}

fn spawn_server() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = Server {
        url: format!("http://{}", listener.local_addr().unwrap()),
        ws: Arc::default(),
        ws_mode: Arc::default(),
        refresh_401: Arc::default(),
        stop: Arc::default(),
    };
    let bg = server.clone();
    std::thread::spawn(move || {
        let mut logins = 0;
        while !bg.stop.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let mut peek = [0u8; 64];
            let n = stream.peek(&mut peek).unwrap_or(0);
            if String::from_utf8_lossy(&peek[..n]).starts_with("GET /v1/ws") {
                bg.ws.fetch_add(1, Ordering::SeqCst);
                let mode = bg.ws_mode.load(Ordering::SeqCst);
                if mode == WS_REJECT_401 {
                    let mut buf = [0u8; 8192];
                    let _ = stream.read(&mut buf);
                    respond(
                        &mut stream,
                        "401 Unauthorized",
                        r#"{"code":"unauthorized","message":"no"}"#,
                    );
                    continue;
                }
                std::thread::spawn(move || serve_ws(stream, mode));
                continue;
            }
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let line = req.lines().next().unwrap_or("").to_string();
            if line.starts_with("POST /v1/auth/login ") {
                logins += 1;
                respond(
                    &mut stream,
                    "200 OK",
                    &format!(
                        r#"{{"access_token":"access-{logins}","refresh_token":"refresh-{logins}","user_id":"00000000-0000-0000-0000-000000000001","device_id":"00000000-0000-0000-0000-00000001{logins:04x}","session_id":"00000000-0000-0000-0000-00000002{logins:04x}","access_expires_at":"2099-01-01T00:00:00Z"}}"#
                    ),
                );
            } else if line.starts_with("POST /v1/auth/refresh ") {
                if bg.refresh_401.load(Ordering::SeqCst) {
                    respond(
                        &mut stream,
                        "401 Unauthorized",
                        r#"{"code":"unauthorized","message":"no"}"#,
                    );
                } else {
                    respond(
                        &mut stream,
                        "200 OK",
                        r#"{"access_token":"access-r","refresh_token":"refresh-r","access_expires_at":"2099-01-01T00:00:00Z"}"#,
                    );
                }
            } else if line.starts_with("GET /v1/me ") {
                respond(
                    &mut stream,
                    "200 OK",
                    r#"{"user_id":"00000000-0000-0000-0000-000000000001","handle":"alice","email":"alice@example.test","created_at":"2026-12-08T00:00:00Z"}"#,
                );
            } else if line.starts_with("GET /v1/conversations") {
                respond(&mut stream, "200 OK", r#"{"conversations":[]}"#);
            } else if line.starts_with("DELETE /v1/devices/") {
                respond(&mut stream, "204 No Content", "");
            } else {
                respond(&mut stream, "404 Not Found", "");
            }
        }
    });
    server
}

async fn wait_state(engine: &EngineRuntime, want: SyncState) -> bool {
    let mut state = engine.chat_state();
    tokio::time::timeout(Duration::from_secs(3), async {
        while *state.borrow_and_update() != want {
            if state.changed().await.is_err() {
                return;
            }
        }
    })
    .await
    .is_ok()
}

fn run(engine: &Arc<EngineRuntime>, f: impl std::future::Future<Output = ()> + Send + 'static) {
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        f.await;
        done.send(()).unwrap();
    });
    completion.recv_timeout(Duration::from_secs(20)).unwrap();
}

fn login_live(engine: &Arc<EngineRuntime>, server: &Server, what: &'static str) {
    let runner = engine.clone();
    let ws = server.ws.clone();
    run(engine, async move {
        let before = ws.load(Ordering::SeqCst);
        runner
            .account()
            .unwrap()
            .login("alice".into(), "pw".into(), "android".into(), None)
            .await
            .unwrap();
        runner.account_me().await.unwrap();
        assert!(
            wait_state(&runner, SyncState::Live).await,
            "{what}: driver not live, state {:?}",
            *runner.chat_state().borrow()
        );
        assert!(ws.load(Ordering::SeqCst) > before, "{what}: no upgrade");
    });
}

fn wait_signed_out(engine: &Arc<EngineRuntime>, what: &'static str) {
    let runner = engine.clone();
    run(engine, async move {
        assert!(wait_state(&runner, SyncState::SignedOut).await, "{what}");
        assert_eq!(
            runner.account().unwrap().whoami().await,
            Err(CoreError::NotSignedIn)
        );
    });
}

/// Starts the one process engine on a fresh fake server with chat configured.
fn start_engine(server: &Server, dir: &std::path::Path) -> Arc<EngineRuntime> {
    let engine = EngineRuntime::start(EngineConfig {
        server_url: server.url.clone(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let data = dir.to_path_buf();
    run(&engine, async move {
        runner.chat_configure(data, vec![1; 32]).await.unwrap();
    });
    engine
}

/// D1: sign-out, then a new login in the same process, must start and
/// connect the chat driver. Covers a local sign-out with a pause and resume
/// while signed out, close 4002, and a rejected refresh (CE-043, PRO-020).
fn sign_out_then_login_connects() {
    let server = spawn_server();
    let dir = tempfile::tempdir().unwrap();
    let engine = start_engine(&server, dir.path());

    // Local sign-out, a screensaver pause while signed out, then a new login.
    login_live(&engine, &server, "first login");
    let runner = engine.clone();
    run(&engine, async move {
        runner.account().unwrap().logout().await.unwrap();
    });
    wait_signed_out(&engine, "local sign-out");
    engine.pause().unwrap();
    engine.resume().unwrap();
    wait_signed_out(&engine, "resume while signed out");
    login_live(&engine, &server, "login after local sign-out");

    // Close 4002 signs out; the next login connects.
    server.ws_mode.store(WS_CLOSE_4002, Ordering::SeqCst);
    engine.pause().unwrap();
    engine.resume().unwrap();
    wait_signed_out(&engine, "4002");
    server.ws_mode.store(WS_LIVE, Ordering::SeqCst);
    login_live(&engine, &server, "login after 4002");

    // A rejected refresh signs out; the next login connects.
    server.ws_mode.store(WS_REJECT_401, Ordering::SeqCst);
    server.refresh_401.store(true, Ordering::SeqCst);
    engine.pause().unwrap();
    engine.resume().unwrap();
    wait_signed_out(&engine, "refresh rejected");
    server.ws_mode.store(WS_LIVE, Ordering::SeqCst);
    server.refresh_401.store(false, Ordering::SeqCst);
    login_live(&engine, &server, "login after refresh rejection");

    engine.shutdown().unwrap();
    server.stop.store(true, Ordering::Relaxed);
}

/// D1 cause 1: a pause delivered while signed out gates sync until resume
/// (CE-047: no socket while paused). A login and chat reads while still
/// paused open no socket; the resume alone, with no further chat call,
/// starts the new session's driver.
fn login_while_paused_connects_on_resume() {
    let server = spawn_server();
    let dir = tempfile::tempdir().unwrap();
    let engine = start_engine(&server, dir.path());
    login_live(&engine, &server, "first login");
    let runner = engine.clone();
    run(&engine, async move {
        runner.account().unwrap().logout().await.unwrap();
    });
    wait_signed_out(&engine, "local sign-out");
    engine.pause().unwrap();
    let runner = engine.clone();
    let ws = server.ws.clone();
    run(&engine, async move {
        let before = ws.load(Ordering::SeqCst);
        runner
            .account()
            .unwrap()
            .login("alice".into(), "pw".into(), "android".into(), None)
            .await
            .unwrap();
        runner.account_me().await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(ws.load(Ordering::SeqCst), before, "no socket while paused");
        assert_eq!(
            *runner.chat_state().borrow(),
            SyncState::Offline { retry_in_ms: 0 }
        );
    });
    engine.resume().unwrap();
    let runner = engine.clone();
    run(&engine, async move {
        assert!(
            wait_state(&runner, SyncState::Live).await,
            "resume must start the new session's driver"
        );
    });
    engine.shutdown().unwrap();
    server.stop.store(true, Ordering::Relaxed);
}

/// Reopening the app after Android Back: a new Dart side attaches with the same
/// configuration to the engine the old one paused. Attaching keeps `Paused`
/// and opens no socket, although account reads work (CE-010, CE-047); the
/// resume brings the chat driver back (CE-012).
fn reattach_while_paused_connects_on_resume() {
    let server = spawn_server();
    let dir = tempfile::tempdir().unwrap();
    let engine = start_engine(&server, dir.path());
    login_live(&engine, &server, "login");
    engine.pause().unwrap();
    let before = server.ws.load(Ordering::SeqCst);

    let reattached = EngineRuntime::start(EngineConfig {
        server_url: server.url.clone(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    assert!(Arc::ptr_eq(&engine, &reattached));
    assert_eq!(reattached.state().unwrap(), EngineState::Paused);
    let runner = reattached.clone();
    run(&reattached, async move {
        runner.account_me().await.unwrap();
        assert_eq!(
            *runner.chat_state().borrow(),
            SyncState::Offline { retry_in_ms: 0 }
        );
    });
    assert_eq!(reattached.state().unwrap(), EngineState::Paused);

    reattached.resume().unwrap();
    let runner = reattached.clone();
    run(&reattached, async move {
        assert!(
            wait_state(&runner, SyncState::Live).await,
            "resume must restart the driver"
        );
    });
    // Exactly one new socket: the paused engine opened none.
    assert_eq!(server.ws.load(Ordering::SeqCst), before + 1);

    engine.shutdown().unwrap();
    server.stop.store(true, Ordering::Relaxed);
}

/// Bursts of concurrent login, sign-out, chat reads, pause and resume; once
/// the app is foreground and signed in, a chat read must bring sync live.
fn concurrent_relogin_settles_live() {
    let server = spawn_server();
    let dir = tempfile::tempdir().unwrap();
    let engine = start_engine(&server, dir.path());
    for round in 0..80u64 {
        let runner = engine.clone();
        run(&engine, async move {
            let mut set = tokio::task::JoinSet::new();
            for k in 0..8u64 {
                let r = runner.clone();
                let op = (round * 7 + k * 3 + round / 5) % 7;
                set.spawn(async move {
                    tokio::time::sleep(Duration::from_millis((round + k) % 4 * 3)).await;
                    match op {
                        0 => {
                            let _ = r
                                .account()
                                .unwrap()
                                .login("alice".into(), "pw".into(), "android".into(), None)
                                .await;
                        }
                        1 => {
                            let _ = r.account().unwrap().logout().await;
                        }
                        2 => {
                            let _ = r.chat().await;
                        }
                        3 => {
                            let _ = r.account_me().await;
                        }
                        4 => {
                            let _ = r.pause();
                            let _ = r.resume();
                        }
                        5 => {
                            let _ = r.pause();
                        }
                        _ => {
                            let _ = r.resume();
                        }
                    }
                });
            }
            while set.join_next().await.is_some() {}
        });
        // Foreground (resume if paused), signed in, one chat read.
        let _ = engine.resume();
        let runner = engine.clone();
        let live = Arc::new(AtomicBool::new(false));
        let flag = live.clone();
        let (done, completion) = std::sync::mpsc::channel();
        engine.spawn(async move {
            let account = runner.account().unwrap();
            if account.whoami().await.is_err() {
                account
                    .login("alice".into(), "pw".into(), "android".into(), None)
                    .await
                    .unwrap();
            }
            let _ = runner.chat().await;
            flag.store(wait_state(&runner, SyncState::Live).await, Ordering::SeqCst);
            let _ = done.send(());
        });
        let finished = completion.recv_timeout(Duration::from_secs(10)).is_ok();
        assert!(
            finished && live.load(Ordering::SeqCst),
            "round {round}: state {:?}, lifecycle {:?}",
            *engine.chat_state().borrow(),
            engine.state()
        );
    }
    engine.shutdown().unwrap();
    server.stop.store(true, Ordering::Relaxed);
}

/// One test: the engine is process-wide, so the journeys run in sequence.
#[test]
fn relogin_journeys_reconnect_chat_sync() {
    sign_out_then_login_connects();
    login_while_paused_connects_on_resume();
    reattach_while_paused_connects_on_resume();
    concurrent_relogin_settles_live();
}
