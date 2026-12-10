#![allow(clippy::unwrap_used)]
use relay_core::{CoreError, EngineConfig, EngineRuntime};

#[test]
fn runtime_requires_configuration_and_sign_in_and_clears_on_shutdown() {
    let engine = EngineRuntime::start(EngineConfig {
        server_url: "http://127.0.0.1:8080".into(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let runner = engine.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        assert!(matches!(
            runner.chat().await,
            Err(CoreError::ChatNotConfigured)
        ));
        assert_eq!(
            runner
                .chat_configure(dir.path().to_path_buf(), vec![1; 31])
                .await,
            Err(CoreError::InvalidInput)
        );
        runner
            .chat_configure(dir.path().to_path_buf(), vec![1; 32])
            .await
            .unwrap();
        assert!(matches!(runner.chat().await, Err(CoreError::NotSignedIn)));
        assert_eq!(runner.account_me_cached().await.unwrap(), None);
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();
    let engine = EngineRuntime::start(EngineConfig {
        server_url: "http://127.0.0.1:8080".into(),
        platform: "android".into(),
        device_name: None,
    })
    .unwrap();
    let runner = engine.clone();
    let (done, completion) = std::sync::mpsc::channel();
    engine.spawn(async move {
        assert!(matches!(
            runner.chat().await,
            Err(CoreError::ChatNotConfigured)
        ));
        done.send(()).unwrap();
    });
    completion
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    engine.shutdown().unwrap();
}
