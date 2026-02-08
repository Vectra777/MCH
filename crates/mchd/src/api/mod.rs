use std::{collections::HashMap, io::Write, net::SocketAddr, path::PathBuf, time::Duration};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, DefaultBodyLimit, Extension, Multipart, Path, Query, State,
    },
    http::{HeaderMap, StatusCode},
    middleware,
    response::Response,
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use mch_core::{
    ActionResponse, AuditLogResponse, BootstrapStatusResponse, CommandRequest, CreateAdminRequest,
    CreateServerRequest, CurseForgeInstallRequest, ImportZipUrlRequest, ListServersResponse,
    LoginRequest, LoginResponse, MetricsResponse, ModrinthResolveRequest, ServerConfigText,
    ServerDetails, SessionResponse, StateChangeEvent, UpdateServerRequest, UserSummary,
    VersionsResponse, WsServerEvent,
};
use tower_http::services::{ServeDir, ServeFile};
use tracing::warn;

use crate::{
    auth::{self, AuthUser},
    config::AppConfig,
    db,
    error::{AppError, AppResult},
    modpack,
    security::{ensure_within, safe_join, safe_server_slug},
    server_props, AppState,
};

pub fn router(state: AppState) -> Router {
    let auth_layer = middleware::from_fn_with_state(state.clone(), auth::auth_middleware);

    let public = Router::new()
        .route("/api/health", get(health))
        .route("/api/bootstrap/status", get(bootstrap_status))
        .route("/api/bootstrap/admin", post(create_admin))
        .route("/api/auth/login", post(login))
        .route("/api/catalog/versions", get(catalog_versions))
        .route("/api/ws/servers/{id}", get(server_ws))
        .with_state(state.clone());

    let protected = Router::new()
        .route("/api/auth/session", get(session))
        .route("/api/servers", get(list_servers).post(create_server))
        .route(
            "/api/servers/{id}",
            get(get_server).patch(update_server).delete(delete_server),
        )
        .route(
            "/api/servers/{id}/config/server-properties",
            get(get_server_properties).put(update_server_properties),
        )
        .route("/api/servers/{id}/start", post(start_server))
        .route("/api/servers/{id}/stop", post(stop_server))
        .route("/api/servers/{id}/restart", post(restart_server))
        .route("/api/servers/{id}/kill", post(kill_server))
        .route("/api/servers/{id}/command", post(send_command))
        .route("/api/servers/{id}/metrics", get(metrics))
        .route("/api/servers/{id}/players", get(players))
        .route(
            "/api/servers/{id}/import/zip",
            post(import_zip).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024)),
        )
        .route("/api/servers/{id}/import/url", post(import_zip_url))
        .route("/api/servers/{id}/modrinth/resolve", post(resolve_modrinth))
        .route("/api/servers/{id}/modrinth/fetch", post(fetch_modrinth))
        .route("/api/servers/{id}/curseforge/fetch", post(fetch_curseforge))
        .route(
            "/api/servers/{id}/backup",
            post(create_backup).get(list_backups),
        )
        .route("/api/servers/{id}/restore/{name}", post(restore_backup))
        .route("/api/audit", get(audit_logs))
        .route_layer(auth_layer)
        .with_state(state.clone());

    let dist = state.cfg.web_dist_dir.clone();
    let index_file = dist.join("index.html");
    let static_service =
        ServeDir::new(dist.clone()).not_found_service(ServeFile::new(index_file.clone()));

    Router::new()
        .merge(public)
        .merge(protected)
        .route_service("/", ServeFile::new(index_file))
        .fallback_service(static_service)
        .with_state(state)
}

async fn health() -> Json<HashMap<&'static str, &'static str>> {
    Json(HashMap::from([("status", "ok")]))
}

async fn bootstrap_status(
    State(state): State<AppState>,
) -> AppResult<Json<BootstrapStatusResponse>> {
    let exists = db::admin_exists(&state.pool).await?;
    Ok(Json(BootstrapStatusResponse {
        needs_admin: !exists,
    }))
}

async fn create_admin(
    State(state): State<AppState>,
    Json(req): Json<CreateAdminRequest>,
) -> AppResult<Json<UserSummary>> {
    if req.username.trim().is_empty() || req.password.len() < 8 {
        return Err(AppError::BadRequest(
            "Username required and password must be >= 8 chars".to_string(),
        ));
    }

    if db::admin_exists(&state.pool).await? {
        return Err(AppError::Conflict("Admin already exists".to_string()));
    }

    let hash = state.auth.hash_password(&req.password)?;
    let user = db::create_admin(&state.pool, req.username.trim(), &hash).await?;
    state
        .audit(Some(user.id), "admin_created", "user", &user.username)
        .await;
    Ok(Json(user))
}

async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<LoginRequest>,
) -> AppResult<Json<LoginResponse>> {
    let key = format!("{}:{}", addr.ip(), req.username.trim().to_lowercase());
    if !state.login_limiter.check_allowed(&key) {
        return Err(AppError::RateLimited);
    }

    let user = db::find_user_by_username(&state.pool, req.username.trim()).await?;
    let Some(user) = user else {
        state.login_limiter.register_failure(&key);
        return Err(AppError::Unauthorized);
    };

    if !state
        .auth
        .verify_password(&user.password_hash, &req.password)
    {
        state.login_limiter.register_failure(&key);
        state
            .audit(
                None,
                "login_failed",
                "user",
                &format!("{} from {}", req.username, addr.ip()),
            )
            .await;
        return Err(AppError::Unauthorized);
    }

    state.login_limiter.register_success(&key);
    let (token, expires_at) = state
        .auth
        .issue_token(user.id, &user.username, &user.role)?;

    state
        .audit(Some(user.id), "login_success", "user", &user.username)
        .await;

    Ok(Json(LoginResponse {
        token,
        expires_at,
        user: UserSummary {
            id: user.id,
            username: user.username,
            role: user.role,
            created_at: user.created_at,
        },
    }))
}

async fn session(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> AppResult<Json<SessionResponse>> {
    let Some(user) = db::get_user(&state.pool, user.id).await? else {
        return Err(AppError::Unauthorized);
    };
    Ok(Json(SessionResponse { user }))
}

async fn catalog_versions(State(state): State<AppState>) -> Json<VersionsResponse> {
    match crate::catalog::dynamic_versions(&state.http).await {
        Ok(catalog) => Json(catalog),
        Err(e) => {
            tracing::warn!(error = %e, "dynamic catalog failed; using fallback");
            Json(crate::catalog::fallback_versions())
        }
    }
}

async fn list_servers(State(state): State<AppState>) -> AppResult<Json<ListServersResponse>> {
    let servers = db::list_servers(&state.pool)
        .await?
        .into_iter()
        .map(|s| decorate_summary(&state.cfg, s))
        .collect();
    Ok(Json(ListServersResponse { servers }))
}

fn decorate_summary(
    cfg: &AppConfig,
    mut summary: mch_core::ServerSummary,
) -> mch_core::ServerSummary {
    if let Ok(port) = u16::try_from(summary.server_port) {
        summary.public_connect_addr = cfg.public_connect_addr(port);
    } else {
        summary.public_connect_addr = None;
    }
    summary
}

fn decorate_details(cfg: &AppConfig, mut details: ServerDetails) -> ServerDetails {
    if let Ok(port) = u16::try_from(details.server_port) {
        details.public_connect_addr = cfg.public_connect_addr(port);
    } else {
        details.public_connect_addr = None;
    }
    details
}

async fn allocate_server_port(state: &AppState) -> AppResult<u16> {
    let used = db::used_server_ports(&state.pool).await?;
    let start = state.cfg.server_port_start.min(state.cfg.server_port_end);
    let end = state.cfg.server_port_start.max(state.cfg.server_port_end);
    for port in start..=end {
        if used.contains(&port) {
            continue;
        }
        if std::net::TcpListener::bind(("0.0.0.0", port)).is_ok() {
            return Ok(port);
        }
    }

    Err(AppError::Conflict(format!(
        "No available server ports in range {start}-{end}. Adjust MCH_SERVER_PORT_START/MCH_SERVER_PORT_END."
    )))
}

fn ensure_managed_server_root(state: &AppState, root_dir: &str) -> AppResult<PathBuf> {
    let root = PathBuf::from(root_dir);
    let root = if root.is_absolute() {
        root
    } else {
        state.cfg.normalize_path(root)
    };

    if root.exists() {
        ensure_within(&state.cfg.servers_dir(), &root)?;
        return Ok(root);
    }

    let Some(parent) = root.parent() else {
        return Err(AppError::BadRequest("invalid server root dir".to_string()));
    };
    if !parent.exists() {
        return Err(AppError::BadRequest("invalid server root dir".to_string()));
    }
    ensure_within(&state.cfg.servers_dir(), parent)?;
    Ok(root)
}

async fn create_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(req): Json<CreateServerRequest>,
) -> AppResult<Json<ServerDetails>> {
    mch_core::validation::validate_server_request(&req).map_err(AppError::BadRequest)?;

    let slug = safe_server_slug(&req.name);
    if slug.is_empty() {
        return Err(AppError::BadRequest(
            "Server name contains no valid characters".to_string(),
        ));
    }

    let root = state
        .cfg
        .servers_dir()
        .join(format!("{}-{}", slug, Utc::now().timestamp()));
    std::fs::create_dir_all(&root).map_err(AppError::internal)?;

    let server_port = allocate_server_port(&state).await?;
    server_props::ensure_server_port(&root, server_port)?;
    let details =
        db::insert_server(&state.pool, &req, &root.to_string_lossy(), server_port).await?;
    let details = decorate_details(&state.cfg, details);
    state
        .audit(
            Some(user.id),
            "server_created",
            "server",
            &format!("id={} name={} port={server_port}", details.id, details.name),
        )
        .await;

    Ok(Json(details))
}

async fn get_server(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<ServerDetails>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(Json(decorate_details(&state.cfg, server)))
}

async fn update_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateServerRequest>,
) -> AppResult<Json<ServerDetails>> {
    let updated = db::update_server(
        &state.pool,
        id,
        req.name,
        req.java_path,
        req.min_mem_mb,
        req.max_mem_mb,
        req.jvm_args,
    )
    .await?;

    state
        .audit(
            Some(user.id),
            "server_updated",
            "server",
            &format!("id={id}"),
        )
        .await;

    Ok(Json(decorate_details(&state.cfg, updated)))
}

async fn get_server_properties(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<ServerConfigText>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let server_root = ensure_managed_server_root(&state, &server.root_dir)?;
    let properties_path = safe_join(&server_root, PathBuf::from("server.properties").as_path())?;

    let content = if properties_path.exists() {
        std::fs::read_to_string(&properties_path).map_err(AppError::internal)?
    } else {
        String::new()
    };
    Ok(Json(ServerConfigText { content }))
}

async fn update_server_properties(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    Json(req): Json<ServerConfigText>,
) -> AppResult<Json<ActionResponse>> {
    if req.content.len() > 1_000_000 {
        return Err(AppError::BadRequest(
            "server.properties content too large".to_string(),
        ));
    }
    if req.content.contains('\0') {
        return Err(AppError::BadRequest(
            "server.properties cannot contain null bytes".to_string(),
        ));
    }

    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let server_root = ensure_managed_server_root(&state, &server.root_dir)?;
    std::fs::create_dir_all(&server_root).map_err(AppError::internal)?;
    let properties_path = safe_join(&server_root, PathBuf::from("server.properties").as_path())?;
    std::fs::write(&properties_path, req.content.as_bytes()).map_err(AppError::internal)?;

    state
        .audit(
            Some(user.id),
            "server_properties_updated",
            "server",
            &format!("id={id}"),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: "server.properties saved".to_string(),
    }))
}

async fn delete_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;

    if state.supervisor.is_running(id) {
        state.supervisor.kill(id).await?;
        for _ in 0..30 {
            if !state.supervisor.is_running(id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if state.supervisor.is_running(id) {
            return Err(AppError::Conflict(
                "server process did not exit in time".to_string(),
            ));
        }
    }

    let server_root = ensure_managed_server_root(&state, &server.root_dir)?;
    if server_root.exists() {
        std::fs::remove_dir_all(&server_root).map_err(AppError::internal)?;
    }

    let backup_dir = state.cfg.backups_dir().join(id.to_string());
    if backup_dir.exists() {
        ensure_within(&state.cfg.backups_dir(), &backup_dir)?;
        std::fs::remove_dir_all(&backup_dir).map_err(AppError::internal)?;
    }

    let deleted = db::delete_server(&state.pool, id).await?;
    if !deleted {
        return Err(AppError::NotFound);
    }

    state
        .audit(
            Some(user.id),
            "server_deleted",
            "server",
            &format!("id={id} name={}", server.name),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: "server deleted".to_string(),
    }))
}

async fn start_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;
    state.supervisor.start(server).await?;
    state
        .audit(Some(user.id), "server_start", "server", &format!("id={id}"))
        .await;
    Ok(Json(ActionResponse {
        ok: true,
        message: "start requested".to_string(),
    }))
}

async fn stop_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<ActionResponse>> {
    state.supervisor.stop(id).await?;
    state
        .audit(Some(user.id), "server_stop", "server", &format!("id={id}"))
        .await;
    Ok(Json(ActionResponse {
        ok: true,
        message: "stop requested".to_string(),
    }))
}

async fn restart_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;
    state.supervisor.restart(server).await?;
    state
        .audit(
            Some(user.id),
            "server_restart",
            "server",
            &format!("id={id}"),
        )
        .await;
    Ok(Json(ActionResponse {
        ok: true,
        message: "restart requested".to_string(),
    }))
}

async fn kill_server(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<ActionResponse>> {
    state.supervisor.kill(id).await?;
    state
        .audit(Some(user.id), "server_kill", "server", &format!("id={id}"))
        .await;
    Ok(Json(ActionResponse {
        ok: true,
        message: "kill requested".to_string(),
    }))
}

async fn send_command(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    Json(req): Json<CommandRequest>,
) -> AppResult<Json<ActionResponse>> {
    if req.command.trim().is_empty() {
        return Err(AppError::BadRequest("command cannot be empty".to_string()));
    }
    state
        .supervisor
        .send_command(id, req.command.clone())
        .await?;
    state
        .audit(
            Some(user.id),
            "server_command",
            "server",
            &format!("id={id} cmd=***"),
        )
        .await;
    Ok(Json(ActionResponse {
        ok: true,
        message: "command sent".to_string(),
    }))
}

#[derive(Debug, serde::Deserialize)]
struct MetricsQuery {
    minutes: Option<i64>,
}

async fn metrics(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<MetricsQuery>,
) -> AppResult<Json<MetricsResponse>> {
    let minutes = query.minutes.unwrap_or(60).clamp(1, 24 * 60);
    let limit = (minutes * 60 / 2).clamp(10, 20_000);
    let mut points = db::recent_metrics(&state.pool, id, limit).await?;
    points.reverse();
    Ok(Json(MetricsResponse { points }))
}

async fn players(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Vec<mch_core::PlayerStat>>> {
    let players = db::list_players(&state.pool, id).await?;
    Ok(Json(players))
}

async fn import_zip(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    mut multipart: Multipart,
) -> AppResult<Json<ActionResponse>> {
    const MAX_ZIP_BYTES: usize = 2 * 1024 * 1024 * 1024;

    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;

    let mut imported = false;
    while let Some(mut field) = multipart.next_field().await.map_err(AppError::internal)? {
        if field.name() == Some("file") {
            let mut tmp =
                tempfile::NamedTempFile::new_in(state.cfg.tmp_dir()).map_err(AppError::internal)?;
            let mut total = 0usize;
            while let Some(chunk) = field.chunk().await.map_err(AppError::internal)? {
                total = total.saturating_add(chunk.len());
                if total > MAX_ZIP_BYTES {
                    return Err(AppError::BadRequest(
                        "Zip file is too large (max 2 GiB)".to_string(),
                    ));
                }
                tmp.write_all(&chunk).map_err(AppError::internal)?;
            }
            tmp.flush().map_err(AppError::internal)?;
            modpack::import_zip_file(
                &state.http,
                PathBuf::from(&server.root_dir).as_path(),
                tmp.path(),
            )
            .await?;
            imported = true;
            break;
        }
    }

    if !imported {
        return Err(AppError::BadRequest(
            "multipart field 'file' is required".to_string(),
        ));
    }

    state
        .audit(
            Some(user.id),
            "server_zip_import",
            "server",
            &format!("id={id}"),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: "archive imported".to_string(),
    }))
}

async fn import_zip_url(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    Json(req): Json<ImportZipUrlRequest>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;

    let msg = modpack::import_zip_from_url(
        &state.http,
        PathBuf::from(&server.root_dir).as_path(),
        &req.url,
    )
    .await?;

    state
        .audit(
            Some(user.id),
            "server_zip_import_url",
            "server",
            &format!("id={id}"),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: msg,
    }))
}

async fn resolve_modrinth(
    State(state): State<AppState>,
    Path(_id): Path<i64>,
    Json(req): Json<ModrinthResolveRequest>,
) -> AppResult<Json<mch_core::ModrinthProject>> {
    let project = modpack::resolve_modrinth_project(&state.http, &req).await?;
    Ok(Json(project))
}

async fn fetch_modrinth(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    Json(req): Json<ModrinthResolveRequest>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;

    let msg = modpack::fetch_and_install_modrinth(
        &state.http,
        PathBuf::from(&server.root_dir).as_path(),
        &req,
    )
    .await?;

    state
        .audit(
            Some(user.id),
            "server_modrinth_fetch",
            "server",
            &format!("id={id} project={}", req.project),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: msg,
    }))
}

async fn fetch_curseforge(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
    Json(req): Json<CurseForgeInstallRequest>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;

    let msg = modpack::fetch_and_install_curseforge(
        &state.http,
        PathBuf::from(&server.root_dir).as_path(),
        &req.source,
    )
    .await?;

    state
        .audit(
            Some(user.id),
            "server_curseforge_fetch",
            "server",
            &format!("id={id} source={}", req.source),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: msg,
    }))
}

async fn create_backup(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<i64>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let server_backup_dir = state.cfg.backups_dir().join(id.to_string());
    std::fs::create_dir_all(&server_backup_dir).map_err(AppError::internal)?;

    let name = format!("backup-{}.zip", Utc::now().format("%Y%m%d-%H%M%S"));
    let target = safe_join(&server_backup_dir, PathBuf::from(&name).as_path())?;
    modpack::create_zip_backup(PathBuf::from(&server.root_dir).as_path(), &target)?;

    state
        .audit(
            Some(user.id),
            "server_backup",
            "server",
            &format!("id={id} name={name}"),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: format!("backup created: {name}"),
    }))
}

async fn list_backups(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Vec<mch_core::BackupEntry>>> {
    let server_backup_dir = state.cfg.backups_dir().join(id.to_string());
    std::fs::create_dir_all(&server_backup_dir).map_err(AppError::internal)?;

    let mut out = Vec::new();
    for entry in std::fs::read_dir(&server_backup_dir).map_err(AppError::internal)? {
        let entry = entry.map_err(AppError::internal)?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let metadata = entry.metadata().map_err(AppError::internal)?;
        let created = metadata
            .created()
            .or_else(|_| metadata.modified())
            .map_err(AppError::internal)?;
        out.push(mch_core::BackupEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            created_at: created.into(),
            size_bytes: metadata.len(),
        });
    }

    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(Json(out))
}

async fn restore_backup(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((id, name)): Path<(i64, String)>,
) -> AppResult<Json<ActionResponse>> {
    let server = db::get_server(&state.pool, id)
        .await?
        .ok_or(AppError::NotFound)?;

    let backup_file = safe_join(
        &state.cfg.backups_dir().join(id.to_string()),
        PathBuf::from(name.clone()).as_path(),
    )?;
    modpack::restore_zip_backup(&backup_file, PathBuf::from(&server.root_dir).as_path())?;

    state
        .audit(
            Some(user.id),
            "server_restore",
            "server",
            &format!("id={id} backup={name}"),
        )
        .await;

    Ok(Json(ActionResponse {
        ok: true,
        message: format!("restored backup {name}"),
    }))
}

async fn audit_logs(State(state): State<AppState>) -> AppResult<Json<AuditLogResponse>> {
    let entries = db::list_audit(&state.pool, 200).await?;
    Ok(Json(AuditLogResponse { entries }))
}

#[derive(Debug, serde::Deserialize)]
struct WsQuery {
    token: Option<String>,
}

async fn server_ws(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<WsQuery>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    let token = query
        .token
        .or_else(|| auth::AuthService::bearer(&headers))
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let user = state
        .auth
        .decode_token(&token)
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    if user.role != "admin" {
        return Err(StatusCode::FORBIDDEN);
    }

    Ok(ws.on_upgrade(move |socket| ws_loop(state, id, socket)))
}

async fn ws_loop(state: AppState, server_id: i64, mut socket: WebSocket) {
    let server = match db::get_server(&state.pool, server_id).await {
        Ok(Some(v)) => decorate_details(&state.cfg, v),
        Ok(None) => {
            let _ = send_ws_event(
                &mut socket,
                &WsServerEvent::Error("server not found".to_string()),
            )
            .await;
            return;
        }
        Err(e) => {
            let _ =
                send_ws_event(&mut socket, &WsServerEvent::Error(format!("db error: {e}"))).await;
            return;
        }
    };

    let _ = send_ws_event(&mut socket, &WsServerEvent::Snapshot(server)).await;

    for line in state.supervisor.history(server_id, 500) {
        let _ = send_ws_event(&mut socket, &WsServerEvent::ConsoleLine(line)).await;
    }

    let mut rx = state.supervisor.subscribe(server_id);
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        warn!(server_id, error = %e, "ws receive failed");
                        break;
                    }
                }
            }
            event = rx.recv() => {
                match event {
                    Ok(ev) => {
                        if send_ws_event(&mut socket, &ev).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        let _ = send_ws_event(&mut socket, &WsServerEvent::StateChange(StateChangeEvent {
                            server_id,
                            state: mch_core::ServerState::Running,
                            reason: format!("client lagged; skipped {skipped} messages"),
                            ts: Utc::now(),
                        })).await;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

async fn send_ws_event(socket: &mut WebSocket, event: &WsServerEvent) -> Result<(), axum::Error> {
    let payload = serde_json::to_string(event)
        .unwrap_or_else(|_| "{\"type\":\"error\",\"payload\":\"serialization\"}".to_string());
    socket.send(Message::Text(payload.into())).await
}
