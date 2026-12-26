#![allow(clippy::unwrap_used)]

use std::{
    io::ErrorKind,
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

/// Accepts one connection, waiting at most ten seconds, and reads from it in blocking mode.
/// Some systems hand the mode of the listener on to the socket.
pub fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match listener.accept() {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "no request came");
                std::thread::yield_now();
            }
            accepted => {
                let (stream, _) = accepted.unwrap();
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                return stream;
            }
        }
    }
}
