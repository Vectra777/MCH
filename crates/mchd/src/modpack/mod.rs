use std::{
    io::Read,
    path::{Path, PathBuf},
};

use mch_core::{LoaderKind, ModrinthProject, ModrinthResolveRequest};
use reqwest::Client;
use serde::Deserialize;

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
        .find(|f| f.primary)
        .or_else(|| version.files.first())
        .ok_or_else(|| {
            AppError::BadRequest("No downloadable files for project version".to_string())
        })?;

    let bytes = client
        .get(&file.url)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .bytes()
        .await
        .map_err(AppError::internal)?;

    if file.filename.ends_with(".zip") {
        import_zip_bytes(server_root, &bytes)?;
        Ok(format!("Installed Modrinth pack zip {}", file.filename))
    } else {
        let mods_dir = server_root.join("mods");
        std::fs::create_dir_all(&mods_dir).map_err(AppError::internal)?;
        let out = mods_dir.join(&file.filename);
        std::fs::write(&out, &bytes).map_err(AppError::internal)?;
        Ok(format!("Downloaded mod file {}", out.display()))
    }
}

pub fn import_zip_bytes(server_root: &Path, bytes: &[u8]) -> AppResult<()> {
    let reader = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(reader)
        .map_err(|e| AppError::BadRequest(format!("Invalid zip archive: {e}")))?;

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
