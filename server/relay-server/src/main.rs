mod bootstrap;
mod config;
mod transport;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    bootstrap::run().await
}
