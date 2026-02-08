use chrono::{DateTime, Utc};
use mch_core::{
    AuditLogEntry, MetricPoint, PlayerStat, ServerDetails, ServerState, ServerSummary, ServerType,
    UserSummary,
};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    Row, SqlitePool,
};
use std::{collections::HashSet, str::FromStr};

use crate::{
    config::AppConfig,
    error::{AppError, AppResult},
};

pub async fn init_pool(cfg: &AppConfig) -> AppResult<SqlitePool> {
    let options = SqliteConnectOptions::from_str(&cfg.db_url())
        .map_err(AppError::internal)?
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await
        .map_err(AppError::internal)?;
    Ok(pool)
}

pub async fn migrate(pool: &SqlitePool) -> AppResult<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(AppError::internal)
}

pub async fn admin_exists(pool: &SqlitePool) -> AppResult<bool> {
    let row = sqlx::query("SELECT COUNT(1) as c FROM users WHERE role = 'admin'")
        .fetch_one(pool)
        .await
        .map_err(AppError::internal)?;
    let c: i64 = row.try_get("c").map_err(AppError::internal)?;
    Ok(c > 0)
}

pub async fn create_admin(
    pool: &SqlitePool,
    username: &str,
    password_hash: &str,
) -> AppResult<UserSummary> {
    let now = Utc::now();
    let result = sqlx::query(
        "INSERT INTO users (username, password_hash, role, created_at) VALUES (?, ?, 'admin', ?)",
    )
    .bind(username)
    .bind(password_hash)
    .bind(now)
    .execute(pool)
    .await;

    match result {
        Ok(done) => {
            let id = done.last_insert_rowid();
            Ok(UserSummary {
                id,
                username: username.to_string(),
                role: "admin".to_string(),
                created_at: now,
            })
        }
        Err(e) if e.to_string().contains("UNIQUE") => {
            Err(AppError::Conflict("Username already exists".to_string()))
        }
        Err(e) => Err(AppError::internal(e)),
    }
}

pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub password_hash: String,
    pub role: String,
    pub created_at: DateTime<Utc>,
}

pub async fn find_user_by_username(
    pool: &SqlitePool,
    username: &str,
) -> AppResult<Option<UserRow>> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, role, created_at FROM users WHERE username = ?",
    )
    .bind(username)
    .fetch_optional(pool)
    .await
    .map_err(AppError::internal)?;

    Ok(row.map(|r| UserRow {
        id: r.get("id"),
        username: r.get("username"),
        password_hash: r.get("password_hash"),
        role: r.get("role"),
        created_at: r.get("created_at"),
    }))
}

pub async fn get_user(pool: &SqlitePool, user_id: i64) -> AppResult<Option<UserSummary>> {
    let row = sqlx::query("SELECT id, username, role, created_at FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(pool)
        .await
        .map_err(AppError::internal)?;

    Ok(row.map(|r| UserSummary {
        id: r.get("id"),
        username: r.get("username"),
        role: r.get("role"),
        created_at: r.get("created_at"),
    }))
}

fn parse_server_type(input: &str) -> AppResult<ServerType> {
    match input {
        "vanilla" => Ok(ServerType::Vanilla),
        "spigot" => Ok(ServerType::Spigot),
        "paper" => Ok(ServerType::Paper),
        "modded" => Ok(ServerType::Modded),
        "modpack" => Ok(ServerType::Modpack),
        other => Err(AppError::internal(format!("invalid server_type: {other}"))),
    }
}

fn parse_loader(input: Option<String>) -> AppResult<Option<mch_core::LoaderKind>> {
    let Some(value) = input else {
        return Ok(None);
    };
    let loader = match value.as_str() {
        "fabric" => mch_core::LoaderKind::Fabric,
        "forge" => mch_core::LoaderKind::Forge,
        "neoforge" => mch_core::LoaderKind::NeoForge,
        "quilt" => mch_core::LoaderKind::Quilt,
        other => return Err(AppError::internal(format!("invalid loader: {other}"))),
    };
    Ok(Some(loader))
}

fn parse_state(input: &str) -> AppResult<ServerState> {
    match input {
        "stopped" => Ok(ServerState::Stopped),
        "starting" => Ok(ServerState::Starting),
        "running" => Ok(ServerState::Running),
        "stopping" => Ok(ServerState::Stopping),
        "crashed" => Ok(ServerState::Crashed),
        other => Err(AppError::internal(format!("invalid server state: {other}"))),
    }
}

pub async fn list_servers(pool: &SqlitePool) -> AppResult<Vec<ServerSummary>> {
    let rows = sqlx::query(
        "SELECT id, name, server_type, mc_version, server_port, loader, loader_version, state, created_at FROM servers ORDER BY id DESC",
    )
    .fetch_all(pool)
    .await
    .map_err(AppError::internal)?;

    rows.into_iter()
        .map(|r| {
            Ok(ServerSummary {
                id: r.get("id"),
                name: r.get("name"),
                server_type: parse_server_type(r.get::<String, _>("server_type").as_str())?,
                mc_version: r.get("mc_version"),
                server_port: r.get("server_port"),
                loader: parse_loader(r.get("loader"))?,
                loader_version: r.get("loader_version"),
                state: parse_state(r.get::<String, _>("state").as_str())?,
                public_connect_addr: None,
                created_at: r.get("created_at"),
            })
        })
        .collect()
}

pub async fn insert_server(
    pool: &SqlitePool,
    req: &mch_core::CreateServerRequest,
    root_dir: &str,
    server_port: u16,
) -> AppResult<ServerDetails> {
    let now = Utc::now();
    let result = sqlx::query(
        "INSERT INTO servers (name, server_type, mc_version, server_port, loader, loader_version, java_path, min_mem_mb, max_mem_mb, jvm_args, eula_accepted, root_dir, state, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'stopped', ?)",
    )
    .bind(req.name.trim())
    .bind(req.server_type.to_string())
    .bind(&req.mc_version)
    .bind(i64::from(server_port))
    .bind(req.loader.map(|l| l.to_string()))
    .bind(req.loader_version.clone())
    .bind(req.java_path.clone())
    .bind(req.min_mem_mb)
    .bind(req.max_mem_mb)
    .bind(req.jvm_args.clone())
    .bind(req.eula_accepted)
    .bind(root_dir)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| {
        let text = e.to_string();
        if text.contains("servers.server_port") || text.contains("idx_servers_server_port") {
            AppError::Conflict("Server port is already assigned".to_string())
        } else {
            AppError::internal(e)
        }
    })?;

    let id = result.last_insert_rowid();
    get_server(pool, id).await?.ok_or(AppError::NotFound)
}

pub async fn update_server(
    pool: &SqlitePool,
    id: i64,
    name: Option<String>,
    java_path: Option<String>,
    min_mem_mb: Option<i64>,
    max_mem_mb: Option<i64>,
    jvm_args: Option<String>,
) -> AppResult<ServerDetails> {
    let current = get_server(pool, id).await?.ok_or(AppError::NotFound)?;
    let new_name = name.unwrap_or(current.name);
    let new_java_path = java_path.or(current.java_path);
    let new_min = min_mem_mb.unwrap_or(current.min_mem_mb);
    let new_max = max_mem_mb.unwrap_or(current.max_mem_mb);
    let new_jvm = jvm_args.or(current.jvm_args);

    sqlx::query(
        "UPDATE servers SET name = ?, java_path = ?, min_mem_mb = ?, max_mem_mb = ?, jvm_args = ? WHERE id = ?",
    )
    .bind(new_name)
    .bind(new_java_path)
    .bind(new_min)
    .bind(new_max)
    .bind(new_jvm)
    .bind(id)
    .execute(pool)
    .await
    .map_err(AppError::internal)?;

    get_server(pool, id).await?.ok_or(AppError::NotFound)
}

pub async fn get_server(pool: &SqlitePool, id: i64) -> AppResult<Option<ServerDetails>> {
    let row = sqlx::query("SELECT id, name, server_type, mc_version, server_port, loader, loader_version, java_path, min_mem_mb, max_mem_mb, jvm_args, eula_accepted, root_dir, state, created_at FROM servers WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(AppError::internal)?;

    row.map(|r| {
        Ok(ServerDetails {
            id: r.get("id"),
            name: r.get("name"),
            server_type: parse_server_type(r.get::<String, _>("server_type").as_str())?,
            mc_version: r.get("mc_version"),
            server_port: r.get("server_port"),
            loader: parse_loader(r.get("loader"))?,
            loader_version: r.get("loader_version"),
            java_path: r.get("java_path"),
            min_mem_mb: r.get("min_mem_mb"),
            max_mem_mb: r.get("max_mem_mb"),
            jvm_args: r.get("jvm_args"),
            eula_accepted: r.get("eula_accepted"),
            root_dir: r.get("root_dir"),
            state: parse_state(r.get::<String, _>("state").as_str())?,
            public_connect_addr: None,
            created_at: r.get("created_at"),
        })
    })
    .transpose()
}

pub async fn used_server_ports(pool: &SqlitePool) -> AppResult<HashSet<u16>> {
    let rows = sqlx::query("SELECT server_port FROM servers")
        .fetch_all(pool)
        .await
        .map_err(AppError::internal)?;

    let mut out = HashSet::new();
    for row in rows {
        let port: i64 = row.get("server_port");
        if let Ok(port) = u16::try_from(port) {
            out.insert(port);
        }
    }
    Ok(out)
}

pub async fn delete_server(pool: &SqlitePool, id: i64) -> AppResult<bool> {
    let mut tx = pool.begin().await.map_err(AppError::internal)?;

    // Keep deletion robust even if SQLite foreign_keys pragma is disabled.
    sqlx::query("DELETE FROM metrics WHERE server_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
    sqlx::query("DELETE FROM player_stats WHERE server_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;

    let done = sqlx::query("DELETE FROM servers WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;

    tx.commit().await.map_err(AppError::internal)?;
    Ok(done.rows_affected() > 0)
}

pub async fn set_server_state(
    pool: &SqlitePool,
    server_id: i64,
    state: ServerState,
) -> AppResult<()> {
    sqlx::query("UPDATE servers SET state = ? WHERE id = ?")
        .bind(match state {
            ServerState::Stopped => "stopped",
            ServerState::Starting => "starting",
            ServerState::Running => "running",
            ServerState::Stopping => "stopping",
            ServerState::Crashed => "crashed",
        })
        .bind(server_id)
        .execute(pool)
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

pub async fn insert_metric(pool: &SqlitePool, point: &MetricPoint) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO metrics (server_id, timestamp, tps, mspt, players, mem_used_mb, cpu_pct) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(point.server_id)
    .bind(point.timestamp)
    .bind(point.tps)
    .bind(point.mspt)
    .bind(point.players)
    .bind(point.mem_used_mb)
    .bind(point.cpu_pct)
    .execute(pool)
    .await
    .map_err(AppError::internal)?;
    Ok(())
}

pub async fn recent_metrics(
    pool: &SqlitePool,
    server_id: i64,
    limit: i64,
) -> AppResult<Vec<MetricPoint>> {
    let rows = sqlx::query(
        "SELECT server_id, timestamp, tps, mspt, players, mem_used_mb, cpu_pct FROM metrics WHERE server_id = ? ORDER BY timestamp DESC LIMIT ?",
    )
    .bind(server_id)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(AppError::internal)?;

    Ok(rows
        .into_iter()
        .map(|r| MetricPoint {
            server_id: r.get("server_id"),
            timestamp: r.get("timestamp"),
            tps: r.get("tps"),
            mspt: r.get("mspt"),
            players: r.get("players"),
            mem_used_mb: r.get("mem_used_mb"),
            cpu_pct: r.get("cpu_pct"),
        })
        .collect())
}

pub async fn upsert_player(pool: &SqlitePool, player: &PlayerStat) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO player_stats (server_id, player_uuid, name, last_seen, playtime_estimate_secs) VALUES (?, ?, ?, ?, ?) ON CONFLICT(server_id, player_uuid) DO UPDATE SET name = excluded.name, last_seen = excluded.last_seen, playtime_estimate_secs = excluded.playtime_estimate_secs",
    )
    .bind(player.server_id)
    .bind(&player.player_uuid)
    .bind(&player.name)
    .bind(player.last_seen)
    .bind(player.playtime_estimate_secs)
    .execute(pool)
    .await
    .map_err(AppError::internal)?;
    Ok(())
}

pub async fn list_players(pool: &SqlitePool, server_id: i64) -> AppResult<Vec<PlayerStat>> {
    let rows = sqlx::query(
        "SELECT server_id, player_uuid, name, last_seen, playtime_estimate_secs FROM player_stats WHERE server_id = ? ORDER BY last_seen DESC",
    )
    .bind(server_id)
    .fetch_all(pool)
    .await
    .map_err(AppError::internal)?;

    Ok(rows
        .into_iter()
        .map(|r| PlayerStat {
            server_id: r.get("server_id"),
            player_uuid: r.get("player_uuid"),
            name: r.get("name"),
            last_seen: r.get("last_seen"),
            playtime_estimate_secs: r.get("playtime_estimate_secs"),
        })
        .collect())
}

pub async fn insert_audit(
    pool: &SqlitePool,
    actor_user_id: Option<i64>,
    action: &str,
    target: &str,
    detail: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO audit_logs (actor_user_id, action, target, detail, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(actor_user_id)
    .bind(action)
    .bind(target)
    .bind(detail)
    .bind(Utc::now())
    .execute(pool)
    .await
    .map_err(AppError::internal)?;
    Ok(())
}

pub async fn list_audit(pool: &SqlitePool, limit: i64) -> AppResult<Vec<AuditLogEntry>> {
    let rows = sqlx::query(
        "SELECT id, actor_user_id, action, target, detail, created_at FROM audit_logs ORDER BY id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(AppError::internal)?;

    Ok(rows
        .into_iter()
        .map(|r| AuditLogEntry {
            id: r.get("id"),
            actor_user_id: r.get("actor_user_id"),
            action: r.get("action"),
            target: r.get("target"),
            detail: r.get("detail"),
            created_at: r.get("created_at"),
        })
        .collect())
}
