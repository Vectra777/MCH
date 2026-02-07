use async_trait::async_trait;

#[derive(Debug, Clone, Default)]
pub struct RuntimeMetrics {
    pub tps: Option<f32>,
    pub mspt: Option<f32>,
    pub players: Option<i32>,
}

#[async_trait]
pub trait MetricsProvider: Send + Sync {
    async fn sample(&self) -> RuntimeMetrics;
    fn name(&self) -> &'static str;
}

#[derive(Debug, Default)]
pub struct LogDerivedMetricsProvider;

#[async_trait]
impl MetricsProvider for LogDerivedMetricsProvider {
    async fn sample(&self) -> RuntimeMetrics {
        RuntimeMetrics::default()
    }

    fn name(&self) -> &'static str {
        "log-derived"
    }
}

#[derive(Debug, Clone)]
pub struct RconMetricsProvider {
    pub host: String,
    pub port: u16,
    pub password: String,
}

#[async_trait]
impl MetricsProvider for RconMetricsProvider {
    async fn sample(&self) -> RuntimeMetrics {
        // This provider is intentionally pluggable; by default the daemon uses log-derived
        // metrics plus OS process metrics. RCON can be enabled in a future extension.
        RuntimeMetrics::default()
    }

    fn name(&self) -> &'static str {
        "rcon"
    }
}
