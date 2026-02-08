pub mod api;
pub mod auth;
pub mod catalog;
pub mod config;
pub mod db;
pub mod error;
pub mod java;
pub mod metrics;
pub mod modpack;
pub mod provisioning;
pub mod security;
pub mod server_props;
pub mod supervisor;

use std::{net::SocketAddr, time::Duration};

use auth::{AuthService, LoginRateLimiter};
use axum::Router;
use config::AppConfig;
use sqlx::SqlitePool;
use supervisor::Supervisor;
use tracing::info;

use crate::{
    db::{init_pool, migrate},
    error::AppResult,
};

#[derive(Clone)]
pub struct AppState {
    pub cfg: AppConfig,
    pub pool: SqlitePool,
    pub auth: AuthService,
    pub login_limiter: LoginRateLimiter,
    pub supervisor: Supervisor,
    pub http: reqwest::Client,
}

impl AppState {
    pub async fn audit(&self, user_id: Option<i64>, action: &str, target: &str, detail: &str) {
        if let Err(e) = db::insert_audit(&self.pool, user_id, action, target, detail).await {
            tracing::warn!(error = %e, "audit insert failed");
        }
    }
}

pub async fn build_state(cfg: AppConfig) -> AppResult<AppState> {
    cfg.ensure_dirs().map_err(error::AppError::internal)?;
    let pool = init_pool(&cfg).await?;
    migrate(&pool).await?;

    let auth = AuthService::new(&cfg);
    let login_limiter =
        LoginRateLimiter::new(5, Duration::from_secs(300), Duration::from_secs(600));
    let supervisor = Supervisor::new(pool.clone(), cfg.clone());
    let http = reqwest::Client::builder()
        .user_agent("mch/0.1")
        .build()
        .map_err(error::AppError::internal)?;

    Ok(AppState {
        cfg,
        pool,
        auth,
        login_limiter,
        supervisor,
        http,
    })
}

pub async fn run_daemon(cfg: AppConfig) -> anyhow::Result<()> {
    let state = build_state(cfg.clone()).await?;
    let router: Router = api::router(state);

    let addr: SocketAddr = cfg.bind_addr.parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!(%addr, "mchd listening");

    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
