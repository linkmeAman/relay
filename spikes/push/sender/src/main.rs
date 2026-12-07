//! CLI entrypoint for the G1 push spike sender (`send-fcm`, `send-apns`, `serve`).

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use relay_push_spike_sender::{
    apns::ApnsClient,
    config::{ApnsConfig, DeviceToken, FcmConfig},
    fcm::FcmClient,
    server::{SpikeServerState, router},
};
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "relay-push-spike-sender",
    about = "G1 push spike CLI and throwaway server for FCM HTTP v1 and APNs HTTP/2"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Send one generic FCM HTTP v1 notification using a Google service-account JSON file.
    SendFcm {
        /// Target FCM registration token.
        #[arg(long)]
        token: String,
        /// Path to the service-account JSON file.
        #[arg(long, env = "FCM_SERVICE_ACCOUNT_JSON")]
        service_account: PathBuf,
    },
    /// Send one generic APNs HTTP/2 notification using a `.p8` auth key.
    SendApns {
        /// Target hex-encoded APNs device token.
        #[arg(long)]
        token: String,
        /// Path to the Apple `.p8` private key file.
        #[arg(long, env = "APNS_KEY_PATH")]
        key_path: PathBuf,
        /// 10-character Apple Key ID.
        #[arg(long, env = "APNS_KEY_ID")]
        key_id: String,
        /// 10-character Apple Team ID.
        #[arg(long, env = "APNS_TEAM_ID")]
        team_id: String,
        /// App bundle identifier (`apns-topic`).
        #[arg(long, env = "APNS_BUNDLE_ID")]
        bundle_id: String,
        /// Use APNs sandbox (`api.sandbox.push.apple.com`) instead of production.
        #[arg(long, env = "APNS_SANDBOX", default_value_t = true)]
        sandbox: bool,
    },
    /// Run the throwaway HTTP server (`POST /register`, `POST /send`).
    Serve {
        /// Address to bind.
        #[arg(long, env = "PUSH_SPIKE_BIND", default_value = "127.0.0.1:8080")]
        bind: SocketAddr,
        /// Optional FCM service-account JSON path.
        #[arg(long, env = "FCM_SERVICE_ACCOUNT_JSON")]
        service_account: Option<PathBuf>,
        /// Optional APNs `.p8` key path.
        #[arg(long, env = "APNS_KEY_PATH")]
        apns_key_path: Option<PathBuf>,
        /// Optional APNs Key ID.
        #[arg(long, env = "APNS_KEY_ID")]
        apns_key_id: Option<String>,
        /// Optional APNs Team ID.
        #[arg(long, env = "APNS_TEAM_ID")]
        apns_team_id: Option<String>,
        /// Optional APNs Bundle ID.
        #[arg(long, env = "APNS_BUNDLE_ID")]
        apns_bundle_id: Option<String>,
        /// Use APNs sandbox (`api.sandbox.push.apple.com`) instead of production.
        #[arg(long, env = "APNS_SANDBOX", default_value_t = true)]
        apns_sandbox: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::SendFcm {
            token,
            service_account,
        } => {
            let token = DeviceToken::parse(&token).map_err(anyhow::Error::msg)?;
            let client = FcmClient::new(FcmConfig::new(service_account))?;
            let result = client.send_generic(&token).await?;
            println!(
                "FCM sent: status={} message_name={}",
                result.status, result.message_name
            );
        }
        Command::SendApns {
            token,
            key_path,
            key_id,
            team_id,
            bundle_id,
            sandbox,
        } => {
            let token = DeviceToken::parse(&token).map_err(anyhow::Error::msg)?;
            let client = ApnsClient::new(ApnsConfig {
                key_path,
                key_id,
                team_id,
                bundle_id,
                sandbox,
                base_url_override: None,
            })?;
            let result = client.send_generic(&token).await?;
            println!(
                "APNs sent: status={} apns_id={}",
                result.status,
                result.apns_id.as_deref().unwrap_or("none")
            );
        }
        Command::Serve {
            bind,
            service_account,
            apns_key_path,
            apns_key_id,
            apns_team_id,
            apns_bundle_id,
            apns_sandbox,
        } => {
            let fcm_config = service_account.map(FcmConfig::new);
            let apns_config = match (apns_key_path, apns_key_id, apns_team_id, apns_bundle_id) {
                (Some(key_path), Some(key_id), Some(team_id), Some(bundle_id)) => {
                    Some(ApnsConfig {
                        key_path,
                        key_id,
                        team_id,
                        bundle_id,
                        sandbox: apns_sandbox,
                        base_url_override: None,
                    })
                }
                (None, None, None, None) => None,
                _ => {
                    anyhow::bail!(
                        "APNS_KEY_PATH, APNS_KEY_ID, APNS_TEAM_ID, and APNS_BUNDLE_ID must all be set together"
                    );
                }
            };

            let state = SpikeServerState::new(fcm_config, apns_config)?;
            let listener = TcpListener::bind(bind)
                .await
                .with_context(|| format!("failed to bind {bind}"))?;
            tracing::info!(%bind, "push spike throwaway server listening");
            axum::serve(listener, router(state)).await?;
        }
    }

    Ok(())
}
