use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ServerType {
    Vanilla,
    Spigot,
    Paper,
    Modded,
    Modpack,
}

impl Display for ServerType {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let value = match self {
            Self::Vanilla => "vanilla",
            Self::Spigot => "spigot",
            Self::Paper => "paper",
            Self::Modded => "modded",
            Self::Modpack => "modpack",
        };
        f.write_str(value)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Forge,
    NeoForge,
    Quilt,
}

impl Display for LoaderKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let value = match self {
            Self::Fabric => "fabric",
            Self::Forge => "forge",
            Self::NeoForge => "neoforge",
            Self::Quilt => "quilt",
        };
        f.write_str(value)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ServerState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerSummary {
    pub id: i64,
    pub name: String,
    pub server_type: ServerType,
    pub mc_version: String,
    pub server_port: i64,
    pub loader: Option<LoaderKind>,
    pub loader_version: Option<String>,
    pub state: ServerState,
    #[serde(default)]
    pub public_connect_addr: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerDetails {
    pub id: i64,
    pub name: String,
    pub server_type: ServerType,
    pub mc_version: String,
    pub server_port: i64,
    pub loader: Option<LoaderKind>,
    pub loader_version: Option<String>,
    pub java_path: Option<String>,
    pub min_mem_mb: i64,
    pub max_mem_mb: i64,
    pub jvm_args: Option<String>,
    pub eula_accepted: bool,
    pub root_dir: String,
    pub state: ServerState,
    #[serde(default)]
    pub public_connect_addr: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSummary {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricPoint {
    pub server_id: i64,
    pub timestamp: DateTime<Utc>,
    pub tps: Option<f32>,
    pub mspt: Option<f32>,
    pub players: Option<i32>,
    pub mem_used_mb: Option<i64>,
    pub cpu_pct: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStat {
    pub server_id: i64,
    pub player_uuid: String,
    pub name: String,
    pub last_seen: DateTime<Utc>,
    pub playtime_estimate_secs: i64,
}
