use std::collections::HashMap;

use mch_core::{LoaderCatalog, LoaderKind, VersionsResponse};
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Deserialize)]
struct MojangManifest {
    versions: Vec<MojangVersion>,
}

#[derive(Debug, Deserialize)]
struct MojangVersion {
    id: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderEntry {
    loader: FabricLoaderVersion,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderVersion {
    version: String,
    stable: bool,
}

#[derive(Debug, Deserialize)]
struct QuiltLoaderEntry {
    version: String,
    stable: bool,
}

pub async fn dynamic_versions(http: &Client) -> AppResult<VersionsResponse> {
    let minecraft = fetch_minecraft_versions(http).await?;

    let fabric = fetch_fabric_loader_catalog(http, &minecraft)
        .await
        .unwrap_or_default();
    let forge = fetch_forge_loader_catalog(http, &minecraft)
        .await
        .unwrap_or_default();
    let neoforge = fetch_neoforge_loader_catalog(http, &minecraft)
        .await
        .unwrap_or_default();
    let quilt = fetch_quilt_loader_catalog(http, &minecraft)
        .await
        .unwrap_or_default();

    let mut loaders = Vec::new();
    loaders.extend(fabric);
    loaders.extend(forge);
    loaders.extend(neoforge);
    loaders.extend(quilt);

    Ok(VersionsResponse { minecraft, loaders })
}

pub fn fallback_versions() -> VersionsResponse {
    let minecraft = vec![
        "1.20.1".to_string(),
        "1.20.4".to_string(),
        "1.20.6".to_string(),
        "1.21.1".to_string(),
        "1.21.4".to_string(),
    ];

    let mut loaders = Vec::new();
    for mc in &minecraft {
        loaders.push(LoaderCatalog {
            loader: LoaderKind::Fabric,
            minecraft_version: mc.clone(),
            loader_versions: vec!["0.15.11".to_string(), "0.16.10".to_string()],
        });
        loaders.push(LoaderCatalog {
            loader: LoaderKind::Forge,
            minecraft_version: mc.clone(),
            loader_versions: vec![format!("{mc}-47.3.0")],
        });
        loaders.push(LoaderCatalog {
            loader: LoaderKind::NeoForge,
            minecraft_version: mc.clone(),
            loader_versions: vec!["21.1.117".to_string()],
        });
        loaders.push(LoaderCatalog {
            loader: LoaderKind::Quilt,
            minecraft_version: mc.clone(),
            loader_versions: vec!["0.27.1".to_string()],
        });
    }

    VersionsResponse { minecraft, loaders }
}

async fn fetch_minecraft_versions(http: &Client) -> AppResult<Vec<String>> {
    let manifest: MojangManifest = http
        .get("https://launchermeta.mojang.com/mc/game/version_manifest_v2.json")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let out = manifest
        .versions
        .into_iter()
        .filter(|v| v.kind == "release")
        .map(|v| v.id)
        .take(120)
        .collect::<Vec<_>>();

    if out.is_empty() {
        Err(AppError::internal(
            "No release versions from Mojang manifest",
        ))
    } else {
        Ok(out)
    }
}

async fn fetch_fabric_loader_catalog(
    http: &Client,
    minecraft_versions: &[String],
) -> AppResult<Vec<LoaderCatalog>> {
    let mut out = Vec::new();

    for mc in minecraft_versions.iter().take(40) {
        let url = format!("https://meta.fabricmc.net/v2/versions/loader/{mc}");
        let entries: Vec<FabricLoaderEntry> = http
            .get(url)
            .send()
            .await
            .map_err(AppError::internal)?
            .error_for_status()
            .map_err(AppError::internal)?
            .json()
            .await
            .map_err(AppError::internal)?;

        let mut versions = entries
            .into_iter()
            .filter(|e| e.loader.stable)
            .map(|e| e.loader.version)
            .collect::<Vec<_>>();

        versions.sort();
        versions.dedup();
        versions.reverse();
        versions.truncate(20);

        if !versions.is_empty() {
            out.push(LoaderCatalog {
                loader: LoaderKind::Fabric,
                minecraft_version: mc.clone(),
                loader_versions: versions,
            });
        }
    }

    Ok(out)
}

async fn fetch_forge_loader_catalog(
    http: &Client,
    minecraft_versions: &[String],
) -> AppResult<Vec<LoaderCatalog>> {
    let xml = http
        .get("https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .text()
        .await
        .map_err(AppError::internal)?;

    let re = Regex::new(r"<version>([^<]+)</version>").map_err(AppError::internal)?;
    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();
    for cap in re.captures_iter(&xml) {
        let full = cap[1].trim().to_string();
        if !full.starts_with("1.") {
            continue;
        }
        if let Some((mc, _)) = full.split_once('-') {
            grouped.entry(mc.to_string()).or_default().push(full);
        }
    }

    let mut out = Vec::new();
    for mc in minecraft_versions.iter().take(60) {
        let Some(mut versions) = grouped.get(mc).cloned() else {
            continue;
        };
        versions.sort();
        versions.dedup();
        versions.reverse();
        versions.truncate(20);

        out.push(LoaderCatalog {
            loader: LoaderKind::Forge,
            minecraft_version: mc.clone(),
            loader_versions: versions,
        });
    }

    Ok(out)
}

async fn fetch_neoforge_loader_catalog(
    http: &Client,
    minecraft_versions: &[String],
) -> AppResult<Vec<LoaderCatalog>> {
    let xml = http
        .get("https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .text()
        .await
        .map_err(AppError::internal)?;

    let re = Regex::new(r"<version>([^<]+)</version>").map_err(AppError::internal)?;
    let mut all = re
        .captures_iter(&xml)
        .map(|c| c[1].trim().to_string())
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>();

    all.sort();
    all.dedup();
    all.reverse();
    all.truncate(20);

    if all.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for mc in minecraft_versions.iter().take(30) {
        out.push(LoaderCatalog {
            loader: LoaderKind::NeoForge,
            minecraft_version: mc.clone(),
            loader_versions: all.clone(),
        });
    }
    Ok(out)
}

async fn fetch_quilt_loader_catalog(
    http: &Client,
    minecraft_versions: &[String],
) -> AppResult<Vec<LoaderCatalog>> {
    let entries: Vec<QuiltLoaderEntry> = http
        .get("https://meta.quiltmc.org/v3/versions/loader")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    let mut versions = entries
        .into_iter()
        .filter(|e| e.stable)
        .map(|e| e.version)
        .collect::<Vec<_>>();
    versions.sort();
    versions.dedup();
    versions.reverse();
    versions.truncate(20);

    if versions.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for mc in minecraft_versions.iter().take(30) {
        out.push(LoaderCatalog {
            loader: LoaderKind::Quilt,
            minecraft_version: mc.clone(),
            loader_versions: versions.clone(),
        });
    }

    Ok(out)
}
