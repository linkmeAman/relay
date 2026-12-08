#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{net::SocketAddr, sync::Arc};

use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::JoinSet,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::handshake::server::{ErrorResponse, Request, Response},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeInfo {
    pub path_and_query: String,
    pub authorization: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeDecision {
    Accept,
    RejectUnauthorized,
}

pub struct TestWsServer {
    addr: SocketAddr,
    pub upgrades: mpsc::UnboundedReceiver<UpgradeInfo>,
    tasks: JoinSet<()>,
}

impl TestWsServer {
    pub async fn start<A, H, Fut>(authorize: A, handle_conn: H) -> Self
    where
        A: Fn(&UpgradeInfo) -> UpgradeDecision + Send + Sync + 'static,
        H: Fn(WebSocketStream<TcpStream>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (upgrade_tx, upgrade_rx) = mpsc::unbounded_channel();
        let authorize = Arc::new(authorize);
        let handle_conn = Arc::new(handle_conn);
        let mut tasks = JoinSet::new();

        tasks.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let upgrade_tx = upgrade_tx.clone();
                let authorize = Arc::clone(&authorize);
                let handle_conn = Arc::clone(&handle_conn);
                tokio::spawn(async move {
                    let callback =
                        |req: &Request, response: Response| -> Result<Response, ErrorResponse> {
                            let info = UpgradeInfo {
                                path_and_query: req
                                    .uri()
                                    .path_and_query()
                                    .map(|pq| pq.as_str().to_owned())
                                    .unwrap_or_default(),
                                authorization: req
                                    .headers()
                                    .get("authorization")
                                    .and_then(|v| v.to_str().ok())
                                    .map(ToOwned::to_owned),
                            };
                            let decision = authorize(&info);
                            let _ = upgrade_tx.send(info);
                            match decision {
                                UpgradeDecision::Accept => Ok(response),
                                UpgradeDecision::RejectUnauthorized => Err(Response::builder()
                                    .status(401)
                                    .body(Some("unauthorized".into()))
                                    .unwrap()),
                            }
                        };

                    if let Ok(ws) = accept_hdr_async(stream, callback).await {
                        handle_conn(ws).await;
                    }
                });
            }
        });

        Self {
            addr,
            upgrades: upgrade_rx,
            tasks,
        }
    }

    pub fn http_origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn ws_origin(&self) -> String {
        format!("ws://{}", self.addr)
    }
}

impl Drop for TestWsServer {
    fn drop(&mut self) {
        self.tasks.abort_all();
    }
}
