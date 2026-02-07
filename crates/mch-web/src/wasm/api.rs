use gloo_net::http::{Request, RequestBuilder};
use mch_core::{
    ActionResponse, ApiErrorBody, BootstrapStatusResponse, CommandRequest, CreateAdminRequest,
    CreateServerRequest, CurseForgeInstallRequest, ImportZipUrlRequest, ListServersResponse,
    LoginRequest, LoginResponse, MetricPoint, MetricsResponse, ModrinthProject,
    ModrinthResolveRequest, ServerConfigText, ServerDetails, SessionResponse, VersionsResponse,
};
use serde::de::DeserializeOwned;
use web_sys::{File, FormData};

fn token_header(req: RequestBuilder, token: &str) -> RequestBuilder {
    req.header("Authorization", &format!("Bearer {token}"))
}

async fn parse_json<T: DeserializeOwned>(resp: gloo_net::http::Response) -> Result<T, String> {
    if !resp.ok() {
        let text = resp
            .text()
            .await
            .unwrap_or_else(|_| "request failed".to_string());
        if let Ok(body) = serde_json::from_str::<ApiErrorBody>(&text) {
            return Err(body.message);
        }
        return Err(text);
    }
    resp.json::<T>().await.map_err(|e| e.to_string())
}

pub async fn bootstrap_status() -> Result<BootstrapStatusResponse, String> {
    let resp = Request::get("/api/bootstrap/status")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn create_admin(req: CreateAdminRequest) -> Result<(), String> {
    let resp = Request::post("/api/bootstrap/admin")
        .json(&req)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(resp
            .text()
            .await
            .unwrap_or_else(|_| "create admin failed".to_string()));
    }
    Ok(())
}

pub async fn login(req: LoginRequest) -> Result<LoginResponse, String> {
    let resp = Request::post("/api/auth/login")
        .json(&req)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn session(token: &str) -> Result<SessionResponse, String> {
    let resp = token_header(Request::get("/api/auth/session"), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn catalog_versions() -> Result<VersionsResponse, String> {
    let resp = Request::get("/api/catalog/versions")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn list_servers(token: &str) -> Result<ListServersResponse, String> {
    let resp = token_header(Request::get("/api/servers"), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn get_server(token: &str, id: i64) -> Result<ServerDetails, String> {
    let resp = token_header(Request::get(&format!("/api/servers/{id}")), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn create_server(token: &str, req: CreateServerRequest) -> Result<ServerDetails, String> {
    let resp = token_header(Request::post("/api/servers"), token)
        .json(&req)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn get_server_properties(token: &str, id: i64) -> Result<String, String> {
    let resp = token_header(
        Request::get(&format!("/api/servers/{id}/config/server-properties")),
        token,
    )
    .send()
    .await
    .map_err(|e| e.to_string())?;
    let body: ServerConfigText = parse_json(resp).await?;
    Ok(body.content)
}

pub async fn update_server_properties(
    token: &str,
    id: i64,
    content: String,
) -> Result<ActionResponse, String> {
    let req = ServerConfigText { content };
    let resp = token_header(
        Request::put(&format!("/api/servers/{id}/config/server-properties")),
        token,
    )
    .json(&req)
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn delete_server(token: &str, id: i64) -> Result<ActionResponse, String> {
    let resp = token_header(Request::delete(&format!("/api/servers/{id}")), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn server_action(token: &str, id: i64, action: &str) -> Result<ActionResponse, String> {
    let resp = token_header(Request::post(&format!("/api/servers/{id}/{action}")), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn send_command(token: &str, id: i64, command: String) -> Result<ActionResponse, String> {
    let req = CommandRequest { command };
    let resp = token_header(Request::post(&format!("/api/servers/{id}/command")), token)
        .json(&req)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn metrics(token: &str, id: i64, minutes: i64) -> Result<Vec<MetricPoint>, String> {
    let resp = token_header(
        Request::get(&format!("/api/servers/{id}/metrics?minutes={minutes}")),
        token,
    )
    .send()
    .await
    .map_err(|e| e.to_string())?;
    let body: MetricsResponse = parse_json(resp).await?;
    Ok(body.points)
}

pub async fn resolve_modrinth(
    token: &str,
    id: i64,
    req: ModrinthResolveRequest,
) -> Result<ModrinthProject, String> {
    let resp = token_header(
        Request::post(&format!("/api/servers/{id}/modrinth/resolve")),
        token,
    )
    .json(&req)
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn fetch_modrinth(
    token: &str,
    id: i64,
    req: ModrinthResolveRequest,
) -> Result<ActionResponse, String> {
    let resp = token_header(
        Request::post(&format!("/api/servers/{id}/modrinth/fetch")),
        token,
    )
    .json(&req)
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn import_zip_url(token: &str, id: i64, url: String) -> Result<ActionResponse, String> {
    let req = ImportZipUrlRequest { url };
    let resp = token_header(
        Request::post(&format!("/api/servers/{id}/import/url")),
        token,
    )
    .json(&req)
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn fetch_curseforge(
    token: &str,
    id: i64,
    source: String,
) -> Result<ActionResponse, String> {
    let req = CurseForgeInstallRequest { source };
    let resp = token_header(
        Request::post(&format!("/api/servers/{id}/curseforge/fetch")),
        token,
    )
    .json(&req)
    .map_err(|e| e.to_string())?
    .send()
    .await
    .map_err(|e| e.to_string())?;
    parse_json(resp).await
}

pub async fn import_zip_file(token: &str, id: i64, file: File) -> Result<ActionResponse, String> {
    let form = FormData::new().map_err(|_| "failed to create form data".to_string())?;
    form.append_with_blob("file", &file)
        .map_err(|_| "failed to append file".to_string())?;

    let req = token_header(
        Request::post(&format!("/api/servers/{id}/import/zip")),
        token,
    )
    .body(form)
    .map_err(|e| e.to_string())?;

    let resp = req.send().await.map_err(|e| e.to_string())?;
    parse_json(resp).await
}
