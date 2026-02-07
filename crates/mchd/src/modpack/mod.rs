use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    str::FromStr,
};

use mch_core::{LoaderKind, ModrinthProject, ModrinthResolveRequest};
use reqwest::Client;
use serde::Deserialize;
use tempfile::NamedTempFile;

use crate::{
    error::{AppError, AppResult},
    security::safe_join,
};

#[derive(Debug, Deserialize)]
struct ModrinthProjectRaw {
    id: String,
    slug: String,
    title: String,
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthVersionRaw {
    id: String,
    files: Vec<ModrinthFileRaw>,
}

#[derive(Debug, Deserialize)]
struct ModrinthFileRaw {
    url: String,
    primary: bool,
    filename: String,
}

#[derive(Debug, Deserialize)]
struct CurseForgeSearchResponse {
    data: Vec<CurseForgeModData>,
}

#[derive(Debug, Deserialize)]
struct CurseForgeModData {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct CurseForgeDownloadUrlResponse {
    data: String,
}

#[derive(Debug, Deserialize)]
struct MrpackIndex {
    files: Vec<MrpackFile>,
}

#[derive(Debug, Deserialize)]
struct MrpackFile {
    path: String,
    downloads: Vec<String>,
    #[serde(default)]
    env: MrpackEnv,
}

#[derive(Debug, Default, Deserialize)]
struct MrpackEnv {
    server: Option<String>,
}

#[derive(Debug)]
struct MrpackDownload {
    rel_path: PathBuf,
    urls: Vec<String>,
}

pub async fn resolve_modrinth_project(
    client: &Client,
    req: &ModrinthResolveRequest,
) -> AppResult<ModrinthProject> {
    let slug = normalize_project_input(&req.project);
    let project_url = format!("https://api.modrinth.com/v2/project/{slug}");
    let raw: ModrinthProjectRaw = client
        .get(project_url)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let latest_version_id =
        fetch_latest_version_id(client, &raw.id, req.minecraft_version.clone(), req.loader)
            .await
            .ok();

    Ok(ModrinthProject {
        title: raw.title,
        slug: raw.slug,
        project_id: raw.id,
        description: raw.description.unwrap_or_default(),
        latest_version_id,
    })
}

pub async fn fetch_and_install_modrinth(
    client: &Client,
    server_root: &Path,
    req: &ModrinthResolveRequest,
) -> AppResult<String> {
    if is_direct_pack_url(&req.project) {
        return import_zip_from_url(client, server_root, &req.project).await;
    }

    let slug = normalize_project_input(&req.project);
    let project: ModrinthProjectRaw = client
        .get(format!("https://api.modrinth.com/v2/project/{slug}"))
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let version_id = fetch_latest_version_id(
        client,
        &project.id,
        req.minecraft_version.clone(),
        req.loader,
    )
    .await?;

    let version: ModrinthVersionRaw = client
        .get(format!("https://api.modrinth.com/v2/version/{version_id}"))
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let file = version
        .files
        .iter()
        .find(|f| f.primary && is_supported_pack_filename(&f.filename))
        .or_else(|| {
            version.files.iter().find(|f| {
                f.primary
                    && (f.filename.to_ascii_lowercase().contains("server")
                        || f.filename.to_ascii_lowercase().contains("pack"))
            })
        })
        .or_else(|| {
            version
                .files
                .iter()
                .find(|f| is_supported_pack_filename(&f.filename))
        })
        .or_else(|| version.files.first())
        .ok_or_else(|| {
            AppError::BadRequest("No downloadable files for project version".to_string())
        })?;

    import_zip_from_url(client, server_root, &file.url).await
}

pub async fn fetch_and_install_curseforge(
    client: &Client,
    server_root: &Path,
    source: &str,
) -> AppResult<String> {
    if is_direct_pack_url(source) {
        return import_zip_from_url(client, server_root, source).await;
    }

    let parsed = url::Url::parse(source)
        .map_err(|_| AppError::BadRequest("Invalid source URL".to_string()))?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if !host.contains("curseforge.com") {
        return Err(AppError::BadRequest(
            "CurseForge source must be a curseforge.com URL or direct archive URL (.zip/.mrpack)"
                .to_string(),
        ));
    }

    if let Some(url) = parse_curseforge_download_shortcut(&parsed) {
        return import_zip_from_url(client, server_root, &url).await;
    }

    if let Some((slug, file_id)) = parse_curseforge_file_page(&parsed) {
        if let Ok(api_key) = std::env::var("MCH_CURSEFORGE_API_KEY") {
            if let Ok(download_url) =
                fetch_curseforge_download_url(client, &api_key, &slug, file_id).await
            {
                return import_zip_from_url(client, server_root, &download_url).await;
            }
        }

        let fallback =
            format!("https://www.curseforge.com/minecraft/modpacks/{slug}/download/{file_id}/file");
        return import_zip_from_url(client, server_root, &fallback).await;
    }

    Err(AppError::BadRequest(
        "Unsupported CurseForge URL. Provide a file URL or direct server archive URL (.zip/.mrpack).".to_string(),
    ))
}

pub async fn import_zip_from_url(
    client: &Client,
    server_root: &Path,
    url: &str,
) -> AppResult<String> {
    if !is_http_url(url) {
        return Err(AppError::BadRequest(
            "Only HTTP/HTTPS URLs are allowed".to_string(),
        ));
    }
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?;

    let mut tmp = NamedTempFile::new().map_err(AppError::internal)?;
    let mut total = 0usize;
    while let Some(chunk) = resp.chunk().await.map_err(AppError::internal)? {
        total = total.saturating_add(chunk.len());
        if total > 2 * 1024 * 1024 * 1024 {
            return Err(AppError::BadRequest(
                "Archive is too large (max 2 GiB)".to_string(),
            ));
        }
        tmp.write_all(&chunk).map_err(AppError::internal)?;
    }
    tmp.flush().map_err(AppError::internal)?;

    import_zip_file(client, server_root, tmp.path()).await?;
    Ok(format!("Imported archive from {url}"))
}

pub fn import_zip_bytes(server_root: &Path, bytes: &[u8]) -> AppResult<()> {
    let reader = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(reader)
        .map_err(|e| AppError::BadRequest(format!("Invalid zip archive: {e}")))?;
    extract_zip(server_root, &mut zip)
}

pub async fn import_zip_file(
    client: &Client,
    server_root: &Path,
    zip_file: &Path,
) -> AppResult<()> {
    let file = std::fs::File::open(zip_file).map_err(AppError::internal)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| AppError::BadRequest(format!("Invalid zip archive: {e}")))?;
    if zip.by_name("modrinth.index.json").is_ok() {
        let downloads = extract_mrpack(server_root, &mut zip)?;
        drop(zip);
        download_mrpack_files(client, server_root, &downloads).await
    } else {
        extract_zip(server_root, &mut zip)
    }
}

fn extract_mrpack<R: std::io::Read + std::io::Seek>(
    server_root: &Path,
    zip: &mut zip::ZipArchive<R>,
) -> AppResult<Vec<MrpackDownload>> {
    let mut manifest_file = zip
        .by_name("modrinth.index.json")
        .map_err(|_| AppError::BadRequest("mrpack missing modrinth.index.json".to_string()))?;
    let mut manifest_text = String::new();
    manifest_file
        .read_to_string(&mut manifest_text)
        .map_err(AppError::internal)?;
    let manifest: MrpackIndex = serde_json::from_str(&manifest_text)
        .map_err(|e| AppError::BadRequest(format!("Invalid modrinth.index.json: {e}")))?;
    drop(manifest_file);

    // Keep the manifest in the instance root so launch-time provisioning can
    // infer loader + minecraft runtime requirements.
    std::fs::write(
        server_root.join("modrinth.index.json"),
        manifest_text.as_bytes(),
    )
    .map_err(AppError::internal)?;

    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(AppError::internal)?;
        let enclosed = file
            .enclosed_name()
            .map(PathBuf::from)
            .ok_or_else(|| AppError::BadRequest("Archive contains unsafe path".to_string()))?;
        let rel = enclosed.to_string_lossy().replace('\\', "/");
        let stripped = rel
            .strip_prefix("overrides/")
            .or_else(|| rel.strip_prefix("server-overrides/"));

        let Some(stripped_rel) = stripped else {
            continue;
        };
        if stripped_rel.is_empty() || stripped_rel.ends_with('/') {
            continue;
        }

        let rel_path = normalize_manifest_rel_path(stripped_rel)?;
        let out_path = safe_join(server_root, rel_path.as_path())?;
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(AppError::internal)?;
        }
        let mut out_file = std::fs::File::create(&out_path).map_err(AppError::internal)?;
        std::io::copy(&mut file, &mut out_file).map_err(AppError::internal)?;
    }

    let mut downloads = Vec::new();
    for file in manifest.files {
        if !mrpack_file_required_for_server(&file) {
            continue;
        }
        let rel_path = normalize_manifest_rel_path(&file.path)?;
        let urls = file
            .downloads
            .into_iter()
            .filter(|u| is_http_url(u))
            .collect::<Vec<_>>();
        if urls.is_empty() {
            continue;
        }
        downloads.push(MrpackDownload { rel_path, urls });
    }

    Ok(downloads)
}

async fn download_mrpack_files(
    client: &Client,
    server_root: &Path,
    downloads: &[MrpackDownload],
) -> AppResult<()> {
    for file in downloads {
        let out_path = safe_join(server_root, file.rel_path.as_path())?;
        if let Some(parent) = out_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(AppError::internal)?;
        }

        let mut last_err = None;
        for url in &file.urls {
            let try_download = async {
                let bytes = client
                    .get(url)
                    .send()
                    .await
                    .map_err(AppError::internal)?
                    .error_for_status()
                    .map_err(AppError::internal)?
                    .bytes()
                    .await
                    .map_err(AppError::internal)?;
                tokio::fs::write(&out_path, bytes)
                    .await
                    .map_err(AppError::internal)
            }
            .await;

            match try_download {
                Ok(_) => {
                    last_err = None;
                    break;
                }
                Err(err) => last_err = Some(err),
            }
        }

        if let Some(err) = last_err {
            return Err(AppError::BadRequest(format!(
                "Failed downloading mrpack file {}: {err}",
                file.rel_path.display()
            )));
        }
    }

    Ok(())
}

fn mrpack_file_required_for_server(file: &MrpackFile) -> bool {
    !file
        .env
        .server
        .as_deref()
        .map(|value| value.eq_ignore_ascii_case("unsupported"))
        .unwrap_or(false)
}

fn normalize_manifest_rel_path(path: &str) -> AppResult<PathBuf> {
    let normalized = path.replace('\\', "/");
    let path = normalized.trim_start_matches('/');
    if path.is_empty() {
        return Err(AppError::BadRequest(
            "mrpack file path cannot be empty".to_string(),
        ));
    }
    let mut out = PathBuf::new();
    for component in PathBuf::from_str(path)
        .map_err(AppError::internal)?
        .components()
    {
        match component {
            std::path::Component::Normal(p) => out.push(p),
            std::path::Component::CurDir => {}
            _ => {
                return Err(AppError::BadRequest(
                    "mrpack contains invalid file path".to_string(),
                ))
            }
        }
    }
    Ok(out)
}

fn extract_zip<R: std::io::Read + std::io::Seek>(
    server_root: &Path,
    zip: &mut zip::ZipArchive<R>,
) -> AppResult<()> {
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(AppError::internal)?;
        let enclosed = file
            .enclosed_name()
            .map(PathBuf::from)
            .ok_or_else(|| AppError::BadRequest("Zip contains unsafe path".to_string()))?;

        let out_path = safe_join(server_root, &enclosed)?;
        if file.name().ends_with('/') {
            std::fs::create_dir_all(&out_path).map_err(AppError::internal)?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(AppError::internal)?;
        }
        let mut out_file = std::fs::File::create(&out_path).map_err(AppError::internal)?;
        std::io::copy(&mut file, &mut out_file).map_err(AppError::internal)?;
    }

    Ok(())
}

pub fn create_zip_backup(source_dir: &Path, target_file: &Path) -> AppResult<()> {
    let file = std::fs::File::create(target_file).map_err(AppError::internal)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);

    let mut stack = vec![source_dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in std::fs::read_dir(&path).map_err(AppError::internal)? {
            let entry = entry.map_err(AppError::internal)?;
            let entry_path = entry.path();
            let rel = entry_path
                .strip_prefix(source_dir)
                .map_err(AppError::internal)?;

            let name = rel.to_string_lossy();
            if name.starts_with(".mch_backups") {
                continue;
            }

            if entry_path.is_dir() {
                zip.add_directory(format!("{name}/"), options)
                    .map_err(AppError::internal)?;
                stack.push(entry_path);
            } else {
                zip.start_file(name.replace('\\', "/"), options)
                    .map_err(AppError::internal)?;
                let mut f = std::fs::File::open(&entry_path).map_err(AppError::internal)?;
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).map_err(AppError::internal)?;
                use std::io::Write;
                zip.write_all(&buf).map_err(AppError::internal)?;
            }
        }
    }

    zip.finish().map_err(AppError::internal)?;
    Ok(())
}

pub fn restore_zip_backup(backup_file: &Path, target_dir: &Path) -> AppResult<()> {
    let bytes = std::fs::read(backup_file).map_err(AppError::internal)?;
    import_zip_bytes(target_dir, &bytes)
}

fn normalize_project_input(input: &str) -> String {
    let value = input.trim();
    if let Ok(url) = url::Url::parse(value) {
        if is_direct_pack_url(value) {
            return value.to_string();
        }
        if let Some(segments) = url.path_segments() {
            let items = segments.collect::<Vec<_>>();
            for pair in items.windows(2) {
                if pair[0] == "modpack" || pair[0] == "project" {
                    return pair[1].to_string();
                }
            }
        }
        if let Some(mut segments) = url.path_segments() {
            if let Some(last) = segments.next_back() {
                return last.to_string();
            }
        }
    }
    value.to_string()
}

async fn fetch_latest_version_id(
    client: &Client,
    project_id: &str,
    mc_version: Option<String>,
    loader: Option<LoaderKind>,
) -> AppResult<String> {
    let mut params: Vec<(String, String)> = Vec::new();
    if let Some(v) = mc_version {
        params.push(("game_versions".to_string(), format!("[\"{v}\"]")));
    }
    if let Some(l) = loader {
        params.push(("loaders".to_string(), format!("[\"{}\"]", l)));
    }

    let versions: Vec<ModrinthVersionRaw> = client
        .get(format!(
            "https://api.modrinth.com/v2/project/{project_id}/version"
        ))
        .query(&params)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    versions
        .first()
        .map(|v| v.id.clone())
        .ok_or_else(|| AppError::NotFound)
}

fn is_http_url(value: &str) -> bool {
    url::Url::parse(value)
        .ok()
        .map(|u| u.scheme() == "http" || u.scheme() == "https")
        .unwrap_or(false)
}

fn is_direct_pack_url(value: &str) -> bool {
    if !is_http_url(value) {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    lower.ends_with(".zip")
        || lower.contains(".zip?")
        || lower.ends_with(".mrpack")
        || lower.contains(".mrpack?")
        || lower.contains("download") && lower.contains("file")
}

fn is_supported_pack_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip") || lower.ends_with(".mrpack")
}

fn parse_curseforge_file_page(url: &url::Url) -> Option<(String, i64)> {
    let parts = url.path_segments()?.collect::<Vec<_>>();
    // /minecraft/modpacks/<slug>/files/<file_id>
    if parts.len() >= 5 && parts[0] == "minecraft" && parts[1] == "modpacks" && parts[3] == "files"
    {
        let slug = parts[2].to_string();
        let file_id = parts[4].parse::<i64>().ok()?;
        return Some((slug, file_id));
    }
    None
}

fn parse_curseforge_download_shortcut(url: &url::Url) -> Option<String> {
    let parts = url.path_segments()?.collect::<Vec<_>>();
    // /minecraft/modpacks/<slug>/download/<file_id>/file
    if parts.len() >= 6
        && parts[0] == "minecraft"
        && parts[1] == "modpacks"
        && parts[3] == "download"
        && parts[5] == "file"
    {
        let slug = parts[2];
        let file_id = parts[4];
        return Some(format!(
            "https://www.curseforge.com/minecraft/modpacks/{slug}/download/{file_id}/file"
        ));
    }
    None
}

async fn fetch_curseforge_download_url(
    client: &Client,
    api_key: &str,
    slug: &str,
    file_id: i64,
) -> AppResult<String> {
    let search: CurseForgeSearchResponse = client
        .get("https://api.curseforge.com/v1/mods/search")
        .header("x-api-key", api_key)
        .query(&[
            ("gameId", "432"),
            ("classId", "4471"),
            ("slug", slug),
            ("pageSize", "1"),
        ])
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let mod_id = search
        .data
        .first()
        .map(|m| m.id)
        .ok_or_else(|| AppError::NotFound)?;

    let file: CurseForgeDownloadUrlResponse = client
        .get(format!(
            "https://api.curseforge.com/v1/mods/{mod_id}/files/{file_id}/download-url"
        ))
        .header("x-api-key", api_key)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    if file.data.trim().is_empty() {
        Err(AppError::NotFound)
    } else {
        Ok(file.data)
    }
}
