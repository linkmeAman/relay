use relay_core::chat::{network::NetworkSyncTransport, ports::SyncTransport};
use relay_network::ws::WsError;

#[tokio::test]
async fn invalid_endpoint_is_rejected_before_connecting() {
    let transport = NetworkSyncTransport::new("not a url".to_owned());
    assert!(matches!(
        transport.connect("token".to_owned()).await,
        Err(WsError::InvalidUrl)
    ));
}
