use mchd::{config::AppConfig, run_daemon};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mchd=info,tower_http=info".into()),
        )
        .init();

    let cfg = AppConfig::from_env();
    run_daemon(cfg).await
}
