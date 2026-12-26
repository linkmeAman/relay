#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let tail: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    relay_server::bootstrap::dispatch(&tail).await
}
