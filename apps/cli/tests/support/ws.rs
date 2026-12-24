#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct RequestInfo {
    pub method: String,
    pub path_and_query: String,
    pub authorization: Option<String>,
    pub body: Value,
    pub is_ws_upgrade: bool,
}

pub enum ServerAction {
    Http { status: u16, body: String },
    Ws(Box<dyn FnOnce(WsConn) + Send>),
}

pub enum WsMsg {
    Text(String),
    Close(Option<u16>),
}

pub struct WsConn {
    stream: TcpStream,
}

impl WsConn {
    pub fn send_text(&mut self, text: &str) {
        write_frame(&mut self.stream, 0x81, text.as_bytes()).unwrap();
    }

    pub fn send_json(&mut self, value: &Value) {
        self.send_text(&value.to_string());
    }

    /// Bounds how long [`WsConn::recv`] waits for the client before returning `None`.
    pub fn set_read_timeout(&self, timeout: Duration) {
        self.stream.set_read_timeout(Some(timeout)).unwrap();
    }

    pub fn send_close(&mut self, code: u16) {
        write_close_frame(&mut self.stream, code, "").unwrap();
    }

    pub fn recv(&mut self) -> Option<WsMsg> {
        read_frame(&mut self.stream, true)
    }
}

pub fn write_server_handshake(stream: &mut impl Write, key: &str) -> std::io::Result<()> {
    let accept = sec_websocket_accept(key);
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    )?;
    stream.flush()
}

pub fn write_close_frame(stream: &mut impl Write, code: u16, reason: &str) -> std::io::Result<()> {
    let mut payload = Vec::with_capacity(2 + reason.len());
    payload.extend_from_slice(&code.to_be_bytes());
    payload.extend_from_slice(reason.as_bytes());
    write_frame(stream, 0x88, &payload)
}

pub fn write_frame(stream: &mut impl Write, first_byte: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut header = vec![first_byte];
    let len = payload.len();
    if len < 126 {
        header.push(len as u8);
    } else if len <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    stream.flush()
}

/// Reads the next text or close frame, handling masked client frames and
/// answering pings with pongs. When `reply_close` is true, echoes a close
/// frame before returning `WsMsg::Close`.
#[allow(clippy::panic)]
pub fn read_frame(stream: &mut (impl Read + Write), reply_close: bool) -> Option<WsMsg> {
    loop {
        let mut header = [0u8; 2];
        if stream.read_exact(&mut header).is_err() {
            return None;
        }
        let opcode = header[0] & 0x0f;
        let masked = (header[1] & 0x80) != 0;
        let len_byte = header[1] & 0x7f;
        let len: usize = match len_byte {
            126 => {
                let mut buf = [0u8; 2];
                if stream.read_exact(&mut buf).is_err() {
                    return None;
                }
                u16::from_be_bytes(buf) as usize
            }
            127 => {
                let mut buf = [0u8; 8];
                if stream.read_exact(&mut buf).is_err() {
                    return None;
                }
                usize::try_from(u64::from_be_bytes(buf))
                    .expect("WebSocket frame length exceeds usize::MAX")
            }
            n => n as usize,
        };
        let mask = if masked {
            let mut m = [0u8; 4];
            if stream.read_exact(&mut m).is_err() {
                return None;
            }
            Some(m)
        } else {
            None
        };
        let mut payload = vec![0u8; len];
        if stream.read_exact(&mut payload).is_err() {
            return None;
        }
        if let Some(m) = mask {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= m[i % 4];
            }
        }
        match opcode {
            0x1 => {
                // SEC-001: never include frame bytes in the panic message.
                let text = String::from_utf8(payload).unwrap_or_else(|err| {
                    panic!(
                        "WebSocket text frame payload is not valid UTF-8 (invalid at byte {})",
                        err.utf8_error().valid_up_to()
                    )
                });
                return Some(WsMsg::Text(text));
            }
            0x8 => {
                let code = if payload.len() >= 2 {
                    Some(u16::from_be_bytes([payload[0], payload[1]]))
                } else {
                    None
                };
                if reply_close {
                    let _ = write_frame(stream, 0x88, &[]);
                }
                return Some(WsMsg::Close(code));
            }
            0x9 => {
                // Respond to Ping with Pong so client heartbeat stays happy.
                let _ = write_frame(stream, 0x8a, &payload);
            }
            0xa => {}
            _ => return None,
        }
    }
}

pub struct ServerHandle {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ServerHandle {
    pub fn shutdown(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if !thread::panicking()
            && let Some(thread) = self.thread.take()
        {
            thread.join().unwrap();
        }
    }
}

pub fn start_server<F>(steps: usize, handler: F) -> (String, JoinHandle<()>)
where
    F: Fn(usize, RequestInfo) -> ServerAction + Send + Sync + 'static,
{
    let (url, _, _, thread) = spawn_server(steps, handler);
    (url, thread)
}

pub fn start_stoppable_server<F>(steps: usize, handler: F) -> (String, ServerHandle)
where
    F: Fn(usize, RequestInfo) -> ServerAction + Send + Sync + 'static,
{
    let (url, addr, stop, thread) = spawn_server(steps, handler);
    (
        url,
        ServerHandle {
            addr,
            stop,
            thread: Some(thread),
        },
    )
}

fn spawn_server<F>(
    steps: usize,
    handler: F,
) -> (String, SocketAddr, Arc<AtomicBool>, JoinHandle<()>)
where
    F: Fn(usize, RequestInfo) -> ServerAction + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");
    let handler = Arc::new(handler);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let thread = thread::spawn(move || {
        let mut children = Vec::with_capacity(steps);
        for idx in 0..steps {
            let (stream, _) = listener.accept().unwrap();
            if stop_srv.load(Ordering::SeqCst) {
                drop(stream);
                break;
            }
            let handler = Arc::clone(&handler);
            children.push(thread::spawn(move || {
                handle_connection(idx, stream, handler);
            }));
        }
        for child in children {
            child.join().unwrap();
        }
    });
    (url, addr, stop, thread)
}

fn handle_connection<F>(idx: usize, mut stream: TcpStream, handler: Arc<F>)
where
    F: Fn(usize, RequestInfo) -> ServerAction + Send + Sync + 'static,
{
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    reader.read_line(&mut request_line).unwrap();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap().to_owned();
    let path_and_query = parts.next().unwrap().to_owned();

    let mut headers = HashMap::new();
    let mut line = String::new();
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        let (k, v) = line.trim_end().split_once(':').unwrap();
        headers.insert(k.to_ascii_lowercase(), v.trim().to_owned());
    }

    let length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body_bytes = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body_bytes).unwrap();
    }
    let body = if body_bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body_bytes).unwrap()
    };

    let is_ws_upgrade = headers
        .get("upgrade")
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let info = RequestInfo {
        method,
        path_and_query,
        authorization: headers.get("authorization").cloned(),
        body,
        is_ws_upgrade,
    };

    match handler(idx, info) {
        ServerAction::Http { status, body } => {
            // One write: a client that has left in the meantime cannot break it halfway.
            let response = format!(
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            stream.flush().unwrap();
        }
        ServerAction::Ws(ws_fn) => {
            let key = headers.get("sec-websocket-key").unwrap();
            write_server_handshake(&mut stream, key).unwrap();
            // Hand back unbuffered stream (no unread body bytes on WS GET upgrade).
            ws_fn(WsConn { stream });
        }
    }
}

pub fn sec_websocket_accept(key: &str) -> String {
    let mut input = Vec::from(key.as_bytes());
    input.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64_encode(&sha1(&input))
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for chunk in msg.as_chunks::<64>().0 {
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
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}
