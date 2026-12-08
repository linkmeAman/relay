#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let subcommand = std::env::args().nth(1);
    let path = std::env::args().nth(2);
    relay_server::bootstrap::dispatch(subcommand.as_deref(), path.as_deref()).await
}
