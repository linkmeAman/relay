//! Shared loopback HTTP + WebSocket test server for `relay-core` unit and
//! integration tests.
#[path = "../../../../apps/cli/tests/support/ws.rs"]
mod ws_support;

use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

pub const WS_LIVE: usize = 0;
pub const WS_CLOSE_4002: usize = 1;
pub const WS_REJECT_401: usize = 2;
pub const WS_CLOSE_4012: usize = 3;

#[derive(Default)]
struct ServerState {
    stopped: bool,
    current_http: Option<TcpStream>,
    next_id: u64,
    handlers: HashMap<u64, (TcpStream, JoinHandle<()>)>,
    #[cfg(test)]
    on_accept: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(test)]
    post_ws_gate: Option<std::sync::mpsc::Receiver<()>>,
}

struct ClearCurrentHttp<'a>(&'a Mutex<ServerState>);

impl Drop for ClearCurrentHttp<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_http = None;
    }
}

struct ShutdownOnDrop(TcpStream);

impl Drop for ShutdownOnDrop {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

struct DecrementOnDrop(Arc<AtomicUsize>);

impl Drop for DecrementOnDrop {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
struct WaitOnDrop(Option<std::sync::mpsc::Receiver<()>>);

#[cfg(test)]
impl Drop for WaitOnDrop {
    fn drop(&mut self) {
        if let Some(rx) = self.0.take() {
            let _ = rx.recv();
        }
    }
}

pub struct LoopbackServer {
    pub url: String,
    addr: SocketAddr,
    pub ws: Arc<AtomicUsize>,
    pub ws_mode: Arc<AtomicUsize>,
    pub refresh_401: Arc<AtomicBool>,
    pub stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    state: Arc<Mutex<ServerState>>,
    active_handlers: Arc<AtomicUsize>,
    #[cfg(test)]
    before_handler_join: Option<std::sync::mpsc::Sender<()>>,
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.stopped = true;
            if let Some(http) = state.current_http.take() {
                let _ = http.shutdown(Shutdown::Both);
            }
            for (stream, _) in state.handlers.values() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        let _ = TcpStream::connect(self.addr);
        let accept_res = self.thread.take().map(JoinHandle::join);
        let handlers = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let handlers = std::mem::take(&mut state.handlers);
            for (stream, _) in handlers.values() {
                let _ = stream.shutdown(Shutdown::Both);
            }
            handlers
        };
        #[cfg(test)]
        if let Some(tx) = self.before_handler_join.take() {
            let _ = tx.send(());
        }
        let mut handler_panicked = false;
        for (_, handle) in handlers.into_values() {
            if handle.join().is_err() {
                handler_panicked = true;
            }
        }
        if !std::thread::panicking() {
            assert!(
                !matches!(accept_res, Some(Err(_))),
                "loopback accept thread panicked"
            );
            assert!(!handler_panicked, "loopback WebSocket handler panicked");
        }
    }
}

struct PrefixedStream {
    prefix: Cursor<Vec<u8>>,
    stream: TcpStream,
}

impl Read for PrefixedStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.prefix.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        self.stream.read(buf)
    }
}

impl Write for PrefixedStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn read_http_head(stream: &mut TcpStream) -> std::io::Result<(Vec<u8>, usize)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return Ok((buf, pos + 4));
        }
        if buf.len() >= 64 * 1024 {
            let len = buf.len();
            return Ok((buf, len));
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            let len = buf.len();
            return Ok((buf, len));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

fn parse_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn parse_content_length(head: &str) -> Option<usize> {
    parse_header(head, "content-length").and_then(|v| v.parse::<usize>().ok())
}

/// Accepts one `/v1/ws` upgrade. `WS_CLOSE_4002` and `WS_CLOSE_4012` close at
/// once with their private code; otherwise every `sync.hello` gets
/// `sync.caught_up` and `ws_support::read_frame` answers pings and close frames.
fn serve_ws(mut stream: PrefixedStream, head: &str, mode: usize) {
    let upgraded =
        parse_header(head, "upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let Some(key) = upgraded
        .then(|| parse_header(head, "sec-websocket-key"))
        .flatten()
    else {
        return;
    };
    if ws_support::write_server_handshake(&mut stream, key).is_err() {
        return;
    }
    let close = match mode {
        WS_CLOSE_4002 => Some((4002u16, "session_revoked")),
        WS_CLOSE_4012 => Some((4012u16, "replaced")),
        _ => None,
    };
    if let Some((code, reason)) = close {
        let _ = ws_support::write_close_frame(&mut stream, code, reason);
        while let Some(msg) = ws_support::read_frame(&mut stream, false) {
            if matches!(msg, ws_support::WsMsg::Close(_)) {
                break;
            }
        }
        return;
    }
    while let Some(msg) = ws_support::read_frame(&mut stream, true) {
        match msg {
            ws_support::WsMsg::Text(text) if text.contains("sync.hello") => {
                if ws_support::write_frame(
                    &mut stream,
                    0x81,
                    br#"{"version":1,"type":"sync.caught_up","payload":{"head":0}}"#,
                )
                .is_err()
                {
                    return;
                }
            }
            ws_support::WsMsg::Close(_) => return,
            _ => {}
        }
    }
}

impl LoopbackServer {
    #[allow(clippy::unwrap_used)]
    pub fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let ws = Arc::new(AtomicUsize::new(0));
        let ws_mode = Arc::new(AtomicUsize::new(WS_LIVE));
        let refresh_401 = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(ServerState::default()));
        let active_handlers = Arc::new(AtomicUsize::new(0));
        let (ws_bg, mode_bg, refresh_bg, stop_bg, state_bg, active_bg) = (
            ws.clone(),
            ws_mode.clone(),
            refresh_401.clone(),
            stop.clone(),
            state.clone(),
            active_handlers.clone(),
        );
        let thread = std::thread::spawn(move || {
            let mut logins = 0usize;
            while let Ok((mut stream, _)) = listener.accept() {
                {
                    let mut guard = state_bg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if guard.stopped || stop_bg.load(Ordering::SeqCst) {
                        let _ = stream.shutdown(Shutdown::Both);
                        break;
                    }
                    let Ok(clone) = stream.try_clone() else {
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    };
                    guard.current_http = Some(clone);
                    #[cfg(test)]
                    if let Some(tx) = guard.on_accept.take() {
                        let _ = tx.send(());
                    }
                }
                let _clear_http = ClearCurrentHttp(&state_bg);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let Ok((buf, head_end)) = read_http_head(&mut stream) else {
                    continue;
                };
                if buf.is_empty() {
                    continue;
                }
                if stop_bg.load(Ordering::SeqCst) {
                    let _ = stream.shutdown(Shutdown::Both);
                    break;
                }
                let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                let line = head.lines().next().unwrap_or("");
                let target = line.split_whitespace().nth(1).unwrap_or("");
                let is_ws = line.starts_with("GET ")
                    && (target == "/v1/ws" || target.starts_with("/v1/ws?"));
                if is_ws {
                    ws_bg.fetch_add(1, Ordering::SeqCst);
                    let mode = mode_bg.load(Ordering::SeqCst);
                    if mode == WS_REJECT_401 {
                        respond(
                            &mut stream,
                            "401 Unauthorized",
                            r#"{"code":"unauthorized","message":"no"}"#,
                        );
                        continue;
                    }
                    let _ = stream.set_read_timeout(None);
                    let finished: Vec<JoinHandle<()>> = {
                        let mut guard = state_bg
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let ids: Vec<u64> = guard
                            .handlers
                            .iter()
                            .filter(|(_, (_, handle))| handle.is_finished())
                            .map(|(&id, _)| id)
                            .collect();
                        ids.into_iter()
                            .filter_map(|id| guard.handlers.remove(&id).map(|(_, handle)| handle))
                            .collect()
                    };
                    for handle in finished {
                        assert!(handle.join().is_ok(), "loopback WebSocket handler panicked");
                    }
                    if let (Ok(peer), Ok(handler_sock)) = (stream.try_clone(), stream.try_clone()) {
                        let prefixed = PrefixedStream {
                            prefix: Cursor::new(buf[head_end..].to_vec()),
                            stream,
                        };
                        let mut guard = state_bg
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if guard.stopped || stop_bg.load(Ordering::SeqCst) {
                            guard.current_http = None;
                            let _ = peer.shutdown(Shutdown::Both);
                            let _ = handler_sock.shutdown(Shutdown::Both);
                            break;
                        }
                        let id = guard.next_id;
                        guard.next_id += 1;
                        #[cfg(test)]
                        let post_ws_gate = guard.post_ws_gate.take();
                        let active_for_thread = active_bg.clone();
                        active_for_thread.fetch_add(1, Ordering::SeqCst);
                        let handle = std::thread::spawn(move || {
                            let _active = DecrementOnDrop(active_for_thread);
                            #[cfg(test)]
                            let _gate = WaitOnDrop(post_ws_gate);
                            let _shutdown = ShutdownOnDrop(handler_sock);
                            serve_ws(prefixed, &head, mode);
                        });
                        guard.handlers.insert(id, (peer, handle));
                        guard.current_http = None;
                    } else {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                    continue;
                }
                if let Some(content_len) = parse_content_length(&head) {
                    let remaining = (head_end + content_len).saturating_sub(buf.len());
                    if remaining > 0 {
                        let mut discard = vec![0u8; remaining.min(64 * 1024)];
                        let _ = stream.read_exact(&mut discard);
                    }
                }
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
                    if refresh_bg.load(Ordering::SeqCst) {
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
        Self {
            url: format!("http://{addr}"),
            addr,
            ws,
            ws_mode,
            refresh_401,
            stop,
            thread: Some(thread),
            state,
            active_handlers,
            #[cfg(test)]
            before_handler_join: None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ws_client_connect(addr: &str) -> PrefixedStream {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        write!(
            stream,
            "GET /v1/ws HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .unwrap();
        stream.flush().unwrap();
        let (buf, head_end) = read_http_head(&mut stream).unwrap();
        let head = std::str::from_utf8(&buf[..head_end]).unwrap();
        assert!(head.starts_with("HTTP/1.1 101 "));
        let expected_accept = ws_support::sec_websocket_accept(key);
        assert_eq!(
            parse_header(head, "sec-websocket-accept"),
            Some(expected_accept.as_str())
        );
        PrefixedStream {
            prefix: Cursor::new(buf[head_end..].to_vec()),
            stream,
        }
    }

    fn send_masked_close(stream: &mut impl Write, code: u16) -> std::io::Result<()> {
        let mask = [0x12, 0x34, 0x56, 0x78];
        let raw = code.to_be_bytes();
        let mut frame = [0x88, 0x82, mask[0], mask[1], mask[2], mask[3], 0, 0];
        frame[6] = raw[0] ^ mask[0];
        frame[7] = raw[1] ^ mask[1];
        stream.write_all(&frame)?;
        stream.flush()
    }

    #[test]
    fn handler_exit_closes_client_socket_while_server_lives() {
        let server = LoopbackServer::spawn();
        server.ws_mode.store(WS_CLOSE_4012, Ordering::SeqCst);
        let addr = server.url.strip_prefix("http://").unwrap();
        let mut ws = ws_client_connect(addr);

        let msg = ws_support::read_frame(&mut ws, false).unwrap();
        assert!(matches!(msg, ws_support::WsMsg::Close(Some(4012))));
        send_masked_close(&mut ws, 4012).unwrap();

        let mut eof_buf = [0u8; 16];
        let n = ws.read(&mut eof_buf).unwrap();
        assert_eq!(n, 0, "client must see TCP EOF once handler exits");

        drop(server);
    }

    #[test]
    fn dropping_server_shuts_down_and_joins_running_handler() {
        let server = LoopbackServer::spawn();
        let addr = server.url.strip_prefix("http://").unwrap().to_owned();
        let mut ws = ws_client_connect(&addr);

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let drop_thread = std::thread::spawn(move || {
            drop(server);
            let _ = done_tx.send(());
        });
        assert!(
            done_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "dropping server must shut down and join open WS handler"
        );
        drop_thread.join().unwrap();

        let mut buf = [0u8; 16];
        let read_result = ws.read(&mut buf);
        let closed = matches!(read_result, Ok(0))
            || matches!(
                read_result,
                Err(ref err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe
                    )
            );
        assert!(
            closed,
            "expected closed client socket after server drop, got {read_result:?}"
        );
    }

    #[test]
    fn dropping_server_interrupts_slow_http_client_within_two_seconds() {
        let server = LoopbackServer::spawn();
        let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
        server
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .on_accept = Some(accepted_tx);
        let addr = server.url.strip_prefix("http://").unwrap().to_owned();
        let mut stream = TcpStream::connect(&addr).unwrap();
        stream.write_all(b"GET /v1/me HTTP/1.1\r\n").unwrap();
        assert!(
            accepted_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "accept thread must register and begin reading HTTP connection"
        );

        let (stop_client_tx, stop_client_rx) = std::sync::mpsc::channel::<()>();
        let client_thread = std::thread::spawn(move || {
            loop {
                match stop_client_rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if stream.write_all(b"X").is_err() {
                            break;
                        }
                    }
                }
            }
        });

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let drop_thread = std::thread::spawn(move || {
            drop(server);
            let _ = done_tx.send(());
        });
        assert!(
            done_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "dropping server must interrupt incomplete HTTP read within 2s"
        );
        drop(stop_client_tx);
        client_thread.join().unwrap();
        drop_thread.join().unwrap();
    }

    #[test]
    fn dropping_server_joins_handler_that_just_ended() {
        let mut server = LoopbackServer::spawn();
        server.ws_mode.store(WS_CLOSE_4012, Ordering::SeqCst);
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (before_join_tx, before_join_rx) = std::sync::mpsc::channel();
        server
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .post_ws_gate = Some(release_rx);
        server.before_handler_join = Some(before_join_tx);
        let active = server.active_handlers.clone();

        let addr = server.url.strip_prefix("http://").unwrap().to_owned();
        let mut ws = ws_client_connect(&addr);

        let msg = ws_support::read_frame(&mut ws, false).unwrap();
        assert!(matches!(msg, ws_support::WsMsg::Close(Some(4012))));
        send_masked_close(&mut ws, 4012).unwrap();

        let mut eof_buf = [0u8; 16];
        let n = ws.read(&mut eof_buf).unwrap();
        assert_eq!(
            n, 0,
            "client must see TCP EOF once handler shuts down socket"
        );
        assert_eq!(
            active.load(Ordering::SeqCst),
            1,
            "handler thread is still exiting before server drop"
        );

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let drop_thread = std::thread::spawn(move || {
            drop(server);
            let _ = done_tx.send(());
        });
        assert!(
            before_join_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "server drop must keep finished socket's JoinHandle and reach handler join"
        );
        assert_eq!(
            active.load(Ordering::SeqCst),
            1,
            "server drop must still be waiting to join the handler"
        );
        release_tx.send(()).unwrap();
        assert!(
            done_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "server drop must finish once handler exits"
        );
        drop_thread.join().unwrap();
        assert_eq!(
            active.load(Ordering::SeqCst),
            0,
            "handler thread must be finished after server drop"
        );
    }
}
