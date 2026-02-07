use std::{
    ffi::OsStr,
    io::Cursor,
    path::{Path, PathBuf},
};

use flate2::read::GzDecoder;
use reqwest::Client;
use serde::Deserialize;

use crate::{
    config::AppConfig,
    error::{AppError, AppResult},
};

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: AdoptiumPackage,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    link: String,
    name: String,
}

pub async fn resolve_java_binary(cfg: &AppConfig, mc_version: &str) -> AppResult<PathBuf> {
    let major = recommended_java_major(mc_version);
    resolve_java_binary_major(cfg, major).await
}

pub async fn resolve_java_binary_major(cfg: &AppConfig, major: u32) -> AppResult<PathBuf> {
    let java_dir = cfg.data_dir.join("java").join(major.to_string());

    if let Some(path) = find_java_binary(&java_dir) {
        return Ok(path);
    }

    tokio::fs::create_dir_all(&java_dir)
        .await
        .map_err(AppError::internal)?;
    download_java_runtime(major, &java_dir).await?;

    find_java_binary(&java_dir).ok_or_else(|| {
        AppError::internal("Java runtime download succeeded but java binary not found")
    })
}

pub fn recommended_java_major(mc_version: &str) -> u32 {
    let mut parts = mc_version.split('.');
    let major = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(1);
    let minor = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(20);
    let patch = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);

    if major != 1 {
        return 21;
    }

    if minor <= 16 {
        8
    } else if minor >= 21 || (minor == 20 && patch >= 5) {
        21
    } else {
        17
    }
}

async fn download_java_runtime(major: u32, java_dir: &Path) -> AppResult<()> {
    let client = Client::builder()
        .user_agent("mch/0.1")
        .build()
        .map_err(AppError::internal)?;

    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "aarch64",
        other => other,
    };

    let os = match std::env::consts::OS {
        "linux" => "linux",
        "windows" => "windows",
        "macos" => "mac",
        other => {
            return Err(AppError::BadRequest(format!(
                "Unsupported OS for auto Java download: {other}"
            )));
        }
    };

    let package = match fetch_adoptium_package(&client, major, os, arch, "jre").await {
        Ok(pkg) => pkg,
        Err(_) => fetch_adoptium_package(&client, major, os, arch, "jdk").await?,
    };

    let bytes = client
        .get(&package.link)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .bytes()
        .await
        .map_err(AppError::internal)?;

    let package_name = package.name.to_ascii_lowercase();
    if package_name.ends_with(".zip") {
        extract_zip(&bytes, java_dir)?;
    } else if package_name.ends_with(".tar.gz") || package_name.ends_with(".tgz") {
        extract_tar_gz(&bytes, java_dir)?;
    } else {
        return Err(AppError::BadRequest(format!(
            "Unsupported Java archive format: {}",
            package.name
        )));
    }

    Ok(())
}

async fn fetch_adoptium_package(
    client: &Client,
    major: u32,
    os: &str,
    arch: &str,
    image_type: &str,
) -> AppResult<AdoptiumPackage> {
    let url = format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={arch}&heap_size=normal&image_type={image_type}&jvm_impl=hotspot&os={os}&vendor=eclipse"
    );

    let assets: Vec<AdoptiumAsset> = client
        .get(url)
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    assets
        .into_iter()
        .next()
        .map(|a| a.binary.package)
        .ok_or_else(|| AppError::NotFound)
}

fn find_java_binary(base: &Path) -> Option<PathBuf> {
    if !base.exists() {
        return None;
    }

    let mut stack = vec![base.to_path_buf()];
    while let Some(path) = stack.pop() {
        let entries = std::fs::read_dir(&path).ok()?;
        for entry in entries {
            let entry = entry.ok()?;
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let file_name = p.file_name().and_then(OsStr::to_str).unwrap_or_default();
            if file_name == "java" || file_name == "java.exe" {
                if p.parent()
                    .and_then(|parent| parent.file_name())
                    .and_then(OsStr::to_str)
                    == Some("bin")
                {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn extract_zip(bytes: &[u8], out_dir: &Path) -> AppResult<()> {
    let reader = Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(reader).map_err(AppError::internal)?;

    for idx in 0..zip.len() {
        let mut file = zip.by_index(idx).map_err(AppError::internal)?;
        let Some(rel) = file.enclosed_name().map(PathBuf::from) else {
            return Err(AppError::BadRequest(
                "Zip contained unsafe path".to_string(),
            ));
        };

        let out = out_dir.join(rel);
        if file.is_dir() {
            std::fs::create_dir_all(&out).map_err(AppError::internal)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(AppError::internal)?;
        }

        let mut target = std::fs::File::create(&out).map_err(AppError::internal)?;
        std::io::copy(&mut file, &mut target).map_err(AppError::internal)?;
    }

    Ok(())
}

fn extract_tar_gz(bytes: &[u8], out_dir: &Path) -> AppResult<()> {
    let cursor = Cursor::new(bytes);
    let decoder = GzDecoder::new(cursor);
    let mut archive = tar::Archive::new(decoder);

    for entry in archive.entries().map_err(AppError::internal)? {
        let mut entry = entry.map_err(AppError::internal)?;
        entry.unpack_in(out_dir).map_err(AppError::internal)?;
    }

    Ok(())
}
