use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub bind_addr: String,
    pub data_dir: PathBuf,
    pub web_dist_dir: PathBuf,
    pub public_host: Option<String>,
    pub jwt_secret: String,
    pub jwt_ttl_hours: i64,
    pub default_java_path: Option<String>,
    pub server_port_start: u16,
    pub server_port_end: u16,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let data_dir = std::env::var("MCH_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("./data"));
        let web_dist_dir = std::env::var("MCH_WEB_DIST")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("./web-dist"));

        Self {
            bind_addr: std::env::var("MCH_BIND").unwrap_or_else(|_| "127.0.0.1:3030".to_string()),
            data_dir,
            web_dist_dir,
            public_host: std::env::var("MCH_PUBLIC_HOST")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            jwt_secret: std::env::var("MCH_JWT_SECRET")
                .unwrap_or_else(|_| "change-me-in-production-please".to_string()),
            jwt_ttl_hours: std::env::var("MCH_JWT_TTL_HOURS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(24),
            default_java_path: std::env::var("MCH_DEFAULT_JAVA_PATH").ok(),
            server_port_start: std::env::var("MCH_SERVER_PORT_START")
                .ok()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(25565),
            server_port_end: std::env::var("MCH_SERVER_PORT_END")
                .ok()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(25665),
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(self.servers_dir())?;
        std::fs::create_dir_all(self.backups_dir())?;
        std::fs::create_dir_all(self.tmp_dir())?;
        std::fs::create_dir_all(&self.data_dir)?;
        Ok(())
    }

    pub fn db_url(&self) -> String {
        format!("sqlite://{}", self.db_path().display())
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("mch.db")
    }

    pub fn servers_dir(&self) -> PathBuf {
        self.data_dir.join("servers")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.data_dir.join("tmp")
    }

    pub fn normalize_path<P: AsRef<Path>>(&self, p: P) -> PathBuf {
        if p.as_ref().is_absolute() {
            p.as_ref().to_path_buf()
        } else {
            self.data_dir.join(p)
        }
    }

    pub fn public_connect_addr(&self, server_port: u16) -> Option<String> {
        self.public_host
            .as_ref()
            .map(|host| format!("{host}:{server_port}"))
    }
}
