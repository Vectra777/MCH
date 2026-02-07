use std::path::{Path, PathBuf};

use mch_core::{LoaderKind, ServerDetails, ServerType};
use reqwest::Client;
use serde::Deserialize;
use tokio::process::Command;

use crate::error::{AppError, AppResult};

pub async fn ensure_server_runtime_files(server: &ServerDetails, java_bin: &str) -> AppResult<()> {
    let root = PathBuf::from(&server.root_dir);
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(AppError::internal)?;

    let server_jar = root.join("server.jar");
    if server_jar.exists() {
        return Ok(());
    }

    match server.server_type {
        ServerType::Vanilla => install_vanilla(&root, &server.mc_version).await,
        ServerType::Paper => install_paper(&root, &server.mc_version).await,
        ServerType::Spigot => install_spigot(&root, &server.mc_version).await,
        ServerType::Modded => match server.loader {
            Some(LoaderKind::Fabric) => {
                let loader_version = server.loader_version.clone().ok_or_else(|| {
                    AppError::BadRequest("Fabric requires a loader version".to_string())
                })?;
                install_fabric(&root, &server.mc_version, &loader_version).await
            }
            Some(LoaderKind::Forge) => {
                let loader_version = server.loader_version.clone().ok_or_else(|| {
                    AppError::BadRequest("Forge requires a loader version".to_string())
                })?;
                install_forge(&root, &server.mc_version, &loader_version, java_bin).await
            }
            Some(LoaderKind::NeoForge) => Err(AppError::BadRequest(
                "NeoForge auto-provision is not implemented yet. Import a prepared server zip or place server.jar manually."
                    .to_string(),
            )),
            Some(LoaderKind::Quilt) => Err(AppError::BadRequest(
                "Quilt auto-provision is not implemented yet. Import a prepared server zip or place server.jar manually."
                    .to_string(),
            )),
            None => Err(AppError::BadRequest(
                "Modded servers require a loader".to_string(),
            )),
        },
    }
}

#[derive(Debug, Deserialize)]
struct MojangManifest {
    versions: Vec<MojangVersion>,
}

#[derive(Debug, Deserialize)]
struct MojangVersion {
    id: String,
    url: String,
}

#[derive(Debug, Deserialize)]
struct MojangVersionDetails {
    downloads: MojangDownloads,
}

#[derive(Debug, Deserialize)]
struct MojangDownloads {
    server: Option<MojangDownloadEntry>,
}

#[derive(Debug, Deserialize)]
struct MojangDownloadEntry {
    url: String,
}

async fn install_vanilla(root: &Path, mc_version: &str) -> AppResult<()> {
    let client = http_client()?;
    let manifest: MojangManifest = client
        .get("https://launchermeta.mojang.com/mc/game/version_manifest_v2.json")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let version = manifest
        .versions
        .into_iter()
        .find(|v| v.id == mc_version)
        .ok_or_else(|| AppError::BadRequest(format!("Unknown Minecraft version: {mc_version}")))?;

    let details: MojangVersionDetails = client
        .get(version.url)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let Some(server_dl) = details.downloads.server else {
        return Err(AppError::BadRequest(format!(
            "Vanilla server jar unavailable for version {mc_version}"
        )));
    };

    download_to_file(&client, &server_dl.url, &root.join("server.jar")).await
}

#[derive(Debug, Deserialize)]
struct PaperBuilds {
    builds: Vec<i32>,
}

#[derive(Debug, Deserialize)]
struct PaperBuildInfo {
    downloads: PaperDownloads,
}

#[derive(Debug, Deserialize)]
struct PaperDownloads {
    application: PaperArtifact,
}

#[derive(Debug, Deserialize)]
struct PaperArtifact {
    name: String,
}

async fn install_paper(root: &Path, mc_version: &str) -> AppResult<()> {
    let client = http_client()?;

    let builds: PaperBuilds = client
        .get(format!(
            "https://api.papermc.io/v2/projects/paper/versions/{mc_version}"
        ))
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(|_| {
            AppError::BadRequest(format!("Paper does not publish builds for {mc_version}"))
        })?
        .json()
        .await
        .map_err(AppError::internal)?;

    let build = builds
        .builds
        .into_iter()
        .max()
        .ok_or_else(|| AppError::BadRequest(format!("No Paper builds for {mc_version}")))?;

    let info: PaperBuildInfo = client
        .get(format!(
            "https://api.papermc.io/v2/projects/paper/versions/{mc_version}/builds/{build}"
        ))
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let url = format!(
        "https://api.papermc.io/v2/projects/paper/versions/{mc_version}/builds/{build}/downloads/{}",
        info.downloads.application.name
    );

    download_to_file(&client, &url, &root.join("server.jar")).await
}

async fn install_spigot(root: &Path, mc_version: &str) -> AppResult<()> {
    let client = http_client()?;
    let url = format!("https://download.getbukkit.org/spigot/spigot-{mc_version}.jar");
    download_to_file(&client, &url, &root.join("server.jar"))
        .await
        .map_err(|_| {
            AppError::BadRequest(format!(
                "Could not download Spigot jar for {mc_version}. Try a different version or use Paper."
            ))
        })
}

#[derive(Debug, Deserialize)]
struct FabricInstaller {
    version: String,
    stable: bool,
}

async fn install_fabric(root: &Path, mc_version: &str, loader_version: &str) -> AppResult<()> {
    let client = http_client()?;
    let installers: Vec<FabricInstaller> = client
        .get("https://meta.fabricmc.net/v2/versions/installer")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let installer = installers
        .into_iter()
        .find(|v| v.stable)
        .map(|v| v.version)
        .ok_or_else(|| {
            AppError::BadRequest("No stable Fabric installer version found".to_string())
        })?;

    let url = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{mc_version}/{loader_version}/{installer}/server/jar"
    );

    download_to_file(&client, &url, &root.join("server.jar")).await
}

async fn install_forge(
    root: &Path,
    mc_version: &str,
    loader_version: &str,
    java_bin: &str,
) -> AppResult<()> {
    let client = http_client()?;

    let forge_version = if loader_version.contains('-') {
        loader_version.to_string()
    } else {
        format!("{mc_version}-{loader_version}")
    };

    let installer_name = format!("forge-{forge_version}-installer.jar");
    let installer_path = root.join(&installer_name);
    let installer_url = format!(
        "https://maven.minecraftforge.net/net/minecraftforge/forge/{forge_version}/{installer_name}"
    );

    download_to_file(&client, &installer_url, &installer_path).await?;

    let status = Command::new(java_bin)
        .current_dir(root)
        .arg("-jar")
        .arg(&installer_name)
        .arg("--installServer")
        .status()
        .await
        .map_err(AppError::internal)?;

    if !status.success() {
        return Err(AppError::BadRequest(format!(
            "Forge installer failed for {forge_version}"
        )));
    }

    let candidate = find_forge_launch_jar(root).ok_or_else(|| {
        AppError::BadRequest(
            "Forge install completed, but no launchable forge jar was found".to_string(),
        )
    })?;

    tokio::fs::copy(candidate, root.join("server.jar"))
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

fn find_forge_launch_jar(root: &Path) -> Option<PathBuf> {
    let mut best: Option<PathBuf> = None;

    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries {
        let entry = entry.ok()?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        if !name.ends_with(".jar") || !name.contains("forge") {
            continue;
        }

        if name.contains("installer") {
            continue;
        }

        if name.contains("shim") || name.contains("server") || name.contains("universal") {
            best = Some(path);
        }
    }

    best
}

fn http_client() -> AppResult<Client> {
    Client::builder()
        .user_agent("mch/0.1")
        .build()
        .map_err(AppError::internal)
}

async fn download_to_file(client: &Client, url: &str, out: &Path) -> AppResult<()> {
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

    if let Some(parent) = out.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(AppError::internal)?;
    }
    tokio::fs::write(out, bytes)
        .await
        .map_err(AppError::internal)
}
