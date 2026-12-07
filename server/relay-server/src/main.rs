#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let subcommand = std::env::args().nth(1);
    relay_server::bootstrap::dispatch(subcommand.as_deref()).await
}
