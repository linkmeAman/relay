#![allow(clippy::unwrap_used)]
//! D1 device defect: sign-out followed by a new login in the same process must
//! start and connect chat sync. The journeys use the production engine, account
//! and chat activation against a loopback fake server with a real WebSocket
//! endpoint (CE-043, CE-047, PRO-020).
#[allow(dead_code)]
#[path = "support/loopback.rs"]
mod loopback;

use loopback::{LoopbackServer as Server, WS_CLOSE_4002, WS_LIVE, WS_REJECT_401};
use relay_core::{
    CoreError, EngineConfig, EngineRuntime, EngineState, chat::sync_driver::SyncState,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn spawn_server() -> Server {
    Server::spawn()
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
