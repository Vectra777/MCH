use crate::model::{
    LoaderKind, MetricPoint, ServerDetails, ServerSummary, ServerType, UserSummary,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapStatusResponse {
    pub needs_admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateAdminRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResponse {
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub user: UserSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionResponse {
    pub user: UserSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateServerRequest {
    pub name: String,
    pub server_type: ServerType,
    pub mc_version: String,
    pub loader: Option<LoaderKind>,
    pub loader_version: Option<String>,
    pub java_path: Option<String>,
    pub min_mem_mb: i64,
    pub max_mem_mb: i64,
    pub jvm_args: Option<String>,
    pub eula_accepted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateServerRequest {
    pub name: Option<String>,
    pub java_path: Option<String>,
    pub min_mem_mb: Option<i64>,
    pub max_mem_mb: Option<i64>,
    pub jvm_args: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandRequest {
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResponse {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfigText {
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionsResponse {
    pub minecraft: Vec<String>,
    pub loaders: Vec<LoaderCatalog>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoaderCatalog {
    pub loader: LoaderKind,
    pub minecraft_version: String,
    pub loader_versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthResolveRequest {
    pub project: String,
    pub minecraft_version: Option<String>,
    pub loader: Option<LoaderKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportZipUrlRequest {
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurseForgeInstallRequest {
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthProject {
    pub title: String,
    pub slug: String,
    pub project_id: String,
    pub description: String,
    pub latest_version_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupEntry {
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsResponse {
    pub points: Vec<MetricPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum WsServerEvent {
    ConsoleLine(ConsoleLineEvent),
    StateChange(StateChangeEvent),
    Metrics(MetricPoint),
    Snapshot(ServerDetails),
    Error(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleLineEvent {
    pub server_id: i64,
    pub ts: DateTime<Utc>,
    pub stream: String,
    pub level: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateChangeEvent {
    pub server_id: i64,
    pub state: crate::model::ServerState,
    pub reason: String,
    pub ts: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListServersResponse {
    pub servers: Vec<ServerSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: i64,
    pub actor_user_id: Option<i64>,
    pub action: String,
    pub target: String,
    pub detail: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogResponse {
    pub entries: Vec<AuditLogEntry>,
}
