#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::Value;

pub struct Exchange {
    pub method: &'static str,
    pub path: String,
    pub body: Value,
    pub access: Option<&'static str>,
    pub status: u16,
    pub response: String,
}

/// A local HTTP/1 server which verifies every request before responding.
pub fn server(exchanges: Vec<Exchange>) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        for exchange in exchanges {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(
                line.trim_end(),
                format!("{} {} HTTP/1.1", exchange.method, exchange.path)
            );
            let mut length = 0;
            let mut authorization = None;
            let mut content_type = None;
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let (key, value) = line.trim_end().split_once(':').unwrap();
                match key.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse::<usize>().unwrap(),
                    "authorization" => authorization = Some(value.trim().to_owned()),
                    "content-type" => content_type = Some(value.trim().to_owned()),
                    _ => {}
                }
            }
            assert_eq!(
                authorization,
                exchange.access.map(|s| format!("Bearer {s}"))
            );
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = if body.is_empty() {
                Value::Null
            } else {
                assert_eq!(content_type.as_deref(), Some("application/json"));
                serde_json::from_slice(&body).unwrap()
            };
            assert_eq!(body, exchange.body);
            write!(socket, "HTTP/1.1 {} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", exchange.status, exchange.response.len(), exchange.response).unwrap();
        }
    });
    (url, thread)
}
