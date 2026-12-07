#[tokio::main]
async fn main() -> anyhow::Result<()> {
    relay_server::bootstrap::run().await
}
