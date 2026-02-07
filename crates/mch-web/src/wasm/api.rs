use gloo_net::http::{Request, RequestBuilder};
use mch_core::{
    ActionResponse, BootstrapStatusResponse, CommandRequest, CreateAdminRequest,
    CreateServerRequest, ListServersResponse, LoginRequest, LoginResponse, MetricPoint,
    MetricsResponse, ModrinthProject, ModrinthResolveRequest, ServerDetails, SessionResponse,
    VersionsResponse,
};
use serde::de::DeserializeOwned;

fn token_header(req: RequestBuilder, token: &str) -> RequestBuilder {
    req.header("Authorization", &format!("Bearer {token}"))
}

async fn parse_json<T: DeserializeOwned>(resp: gloo_net::http::Response) -> Result<T, String> {
    if !resp.ok() {
        let text = resp
            .text()
            .await
            .unwrap_or_else(|_| "request failed".to_string());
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
