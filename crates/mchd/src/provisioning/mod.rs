use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use mch_core::{LoaderKind, ServerDetails, ServerType};
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use tokio::process::Command;

use crate::{
    error::{AppError, AppResult},
    java,
};

#[derive(Debug, Clone)]
pub enum LaunchSpec {
    Jar {
        jar: String,
        jvm_args: Vec<String>,
        args: Vec<String>,
        skip_default_memory: bool,
    },
    RawArgs {
        args: Vec<String>,
        skip_default_memory: bool,
    },
}

impl LaunchSpec {
    fn default_jar() -> Self {
        Self::Jar {
            jar: "server.jar".to_string(),
            jvm_args: Vec::new(),
            args: vec!["nogui".to_string()],
            skip_default_memory: false,
        }
    }
}

#[derive(Debug, Deserialize)]
struct MrpackRuntimeManifest {
    #[serde(default)]
    dependencies: HashMap<String, String>,
}

#[derive(Debug, Clone)]
struct ModpackRuntimePlan {
    mc_version: String,
    loader: Option<(LoaderKind, String)>,
}

pub async fn ensure_server_runtime_files(
    server: &ServerDetails,
    java_bin: &str,
) -> AppResult<LaunchSpec> {
    let root = PathBuf::from(&server.root_dir);
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(AppError::internal)?;

    if server.server_type == ServerType::Modpack {
        return prepare_modpack_launch(&root, server, java_bin).await;
    }

    let server_jar = root.join("server.jar");
    if server_jar.exists() {
        return Ok(LaunchSpec::default_jar());
    }

    match server.server_type {
        ServerType::Vanilla => {
            install_vanilla(&root, &server.mc_version).await?;
            Ok(LaunchSpec::default_jar())
        }
        ServerType::Paper => {
            install_paper(&root, &server.mc_version).await?;
            Ok(LaunchSpec::default_jar())
        }
        ServerType::Spigot => {
            install_spigot(&root, &server.mc_version).await?;
            Ok(LaunchSpec::default_jar())
        }
        ServerType::Modded => match server.loader {
            Some(LoaderKind::Fabric) => {
                let loader_version = server.loader_version.clone().ok_or_else(|| {
                    AppError::BadRequest("Fabric requires a loader version".to_string())
                })?;
                install_fabric(&root, &server.mc_version, &loader_version).await?;
                Ok(LaunchSpec::default_jar())
            }
            Some(LoaderKind::Forge) => {
                let loader_version = server.loader_version.clone().ok_or_else(|| {
                    AppError::BadRequest("Forge requires a loader version".to_string())
                })?;
                install_forge(&root, &server.mc_version, &loader_version, java_bin).await?;
                Ok(LaunchSpec::default_jar())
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
        ServerType::Modpack => unreachable!(),
    }
}

pub fn infer_modpack_java_major(root: &Path) -> AppResult<Option<u32>> {
    if let Ok(vars) = read_variables(root.join("variables.txt").as_path()) {
        if let Some(mc_version) = vars.get("MINECRAFT_VERSION").map(|v| v.trim()) {
            if !mc_version.is_empty() {
                return Ok(Some(java::recommended_java_major(mc_version)));
            }
        }
    }

    let candidates = [
        root.join("startserver.sh"),
        root.join("start.sh"),
        root.join("run.sh"),
    ];
    for script in candidates {
        if !script.exists() {
            continue;
        }
        let content = std::fs::read_to_string(&script).map_err(AppError::internal)?;
        if let Some(major) = detect_required_java_from_text(&content) {
            return Ok(Some(major));
        }
        if let Some(mc_version) = extract_shell_assignment(&content, "MINECRAFT_VERSION") {
            return Ok(Some(java::recommended_java_major(mc_version.as_str())));
        }
        if let Some(neoforge_version) = extract_shell_assignment(&content, "NEOFORGE_VERSION") {
            if neoforge_version
                .split('.')
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0)
                >= 21
            {
                return Ok(Some(21));
            }
            return Ok(Some(17));
        }
    }

    let win_candidates = [
        root.join("startserver.bat"),
        root.join("start.bat"),
        root.join("run.bat"),
    ];
    for script in win_candidates {
        if !script.exists() {
            continue;
        }
        let content = std::fs::read_to_string(&script).map_err(AppError::internal)?;
        if let Some(major) = detect_required_java_from_text(&content) {
            return Ok(Some(major));
        }
    }

    if let Some(plan) = read_modrinth_runtime_plan(root)? {
        if let Some((LoaderKind::NeoForge, version)) = &plan.loader {
            if version
                .split('.')
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0)
                >= 21
            {
                return Ok(Some(21));
            }
        }
        return Ok(Some(java::recommended_java_major(&plan.mc_version)));
    }

    Ok(None)
}

async fn prepare_modpack_launch(
    root: &Path,
    server: &ServerDetails,
    java_bin: &str,
) -> AppResult<LaunchSpec> {
    let vars = read_variables(root.join("variables.txt").as_path())?;
    let pack_java_args = parse_pack_java_args(&vars);

    if let Some(spec) = detect_unix_args_launch(root, &pack_java_args)? {
        return Ok(spec);
    }

    if let Some(spec) = prepare_serverstarter_launch(root, &vars, &pack_java_args).await? {
        return Ok(spec);
    }

    if let Some(spec) = prepare_startscript_launch(root, java_bin).await? {
        return Ok(spec);
    }

    if root.join("server.jar").exists() {
        return Ok(LaunchSpec::default_jar());
    }

    if let Some(candidate) = find_root_launch_jar(root) {
        if candidate
            .file_name()
            .and_then(|v| v.to_str())
            .map(|v| v != "server.jar")
            .unwrap_or(false)
        {
            tokio::fs::copy(&candidate, root.join("server.jar"))
                .await
                .map_err(AppError::internal)?;
        }
        return Ok(LaunchSpec::default_jar());
    }

    if let Some(spec) = auto_provision_modpack_runtime(root, server, java_bin).await? {
        return Ok(spec);
    }

    Err(AppError::BadRequest(
        "No launchable runtime found for modpack. Import a server pack with runtime files, or provide a Modrinth .mrpack so mch can auto-provision loader + minecraft runtime."
            .to_string(),
    ))
}

async fn auto_provision_modpack_runtime(
    root: &Path,
    server: &ServerDetails,
    java_bin: &str,
) -> AppResult<Option<LaunchSpec>> {
    let mut plan = read_modrinth_runtime_plan(root)?;
    if plan.is_none() {
        plan = fallback_modpack_runtime_plan(root, server);
    }
    let Some(plan) = plan else {
        return Ok(None);
    };

    match plan.loader {
        Some((LoaderKind::Fabric, loader_version)) => {
            let loader_version = if loader_version.trim().is_empty() {
                latest_fabric_loader_version(&plan.mc_version).await?
            } else {
                loader_version
            };
            install_fabric(root, &plan.mc_version, &loader_version).await?;
            Ok(Some(LaunchSpec::default_jar()))
        }
        Some((LoaderKind::Forge, loader_version)) => {
            if loader_version.trim().is_empty() {
                return Err(AppError::BadRequest(
                    "Could not infer Forge loader version from modpack. Re-import using .mrpack or provide a server pack with runtime."
                        .to_string(),
                ));
            }
            prepare_forge_version_launch(
                root,
                java_bin,
                Some(plan.mc_version.as_str()),
                &loader_version,
            )
            .await
            .map(Some)
        }
        Some((LoaderKind::NeoForge, loader_version)) => {
            if loader_version.trim().is_empty() {
                return Err(AppError::BadRequest(
                    "Could not infer NeoForge loader version from modpack. Re-import using .mrpack or provide a server pack with runtime."
                        .to_string(),
                ));
            }
            prepare_neoforge_version_launch(root, java_bin, &loader_version)
                .await
                .map(Some)
        }
        Some((LoaderKind::Quilt, loader_version)) => {
            let loader_version = if loader_version.trim().is_empty() {
                latest_quilt_loader_version().await?
            } else {
                loader_version
            };
            install_quilt(root, &plan.mc_version, &loader_version).await?;
            Ok(Some(LaunchSpec::default_jar()))
        }
        None => {
            install_vanilla(root, &plan.mc_version).await?;
            Ok(Some(LaunchSpec::default_jar()))
        }
    }
}

fn fallback_modpack_runtime_plan(
    root: &Path,
    server: &ServerDetails,
) -> Option<ModpackRuntimePlan> {
    let mc_version = if is_probable_mc_version(server.mc_version.trim()) {
        server.mc_version.trim().to_string()
    } else {
        infer_minecraft_version_from_mods(root)?
    };
    if mc_version.is_empty() {
        return None;
    }

    let loader = if let Some(loader) = server.loader.clone() {
        let version = server
            .loader_version
            .clone()
            .or_else(|| infer_loader_version_from_mods(root, loader))
            .unwrap_or_default();
        Some((loader, version))
    } else {
        infer_loader_from_mods(root)
    };

    Some(ModpackRuntimePlan { mc_version, loader })
}

fn read_modrinth_runtime_plan(root: &Path) -> AppResult<Option<ModpackRuntimePlan>> {
    let manifest_path = root.join("modrinth.index.json");
    if !manifest_path.exists() {
        return Ok(None);
    }

    let text = std::fs::read_to_string(&manifest_path).map_err(AppError::internal)?;
    let manifest: MrpackRuntimeManifest = serde_json::from_str(&text)
        .map_err(|e| AppError::BadRequest(format!("Invalid modrinth.index.json: {e}")))?;

    let mc_version = manifest
        .dependencies
        .get("minecraft")
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    if mc_version.is_empty() {
        return Ok(None);
    }

    let loader = [
        ("neoforge", LoaderKind::NeoForge),
        ("forge", LoaderKind::Forge),
        ("fabric-loader", LoaderKind::Fabric),
        ("fabric_loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
        ("quilt_loader", LoaderKind::Quilt),
    ]
    .iter()
    .find_map(|(key, kind)| {
        manifest
            .dependencies
            .get(*key)
            .map(|version| (kind.clone(), version.trim().to_string()))
    })
    .filter(|(_, version)| !version.is_empty());

    Ok(Some(ModpackRuntimePlan { mc_version, loader }))
}

fn infer_loader_from_mods(root: &Path) -> Option<(LoaderKind, String)> {
    let mods_dir = root.join("mods");
    if !mods_dir.exists() {
        return None;
    }

    let entries = std::fs::read_dir(mods_dir).ok()?;
    let mut fabric_score = 0;
    let mut quilt_score = 0;
    let mut neoforge_score = 0;
    let mut forge_score = 0;

    for entry in entries.take(300).flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !name.ends_with(".jar") {
            continue;
        }
        if name.contains("neoforge") {
            neoforge_score += 3;
        }
        if name.contains("fabric") {
            fabric_score += 2;
        }
        if name.contains("quilt") {
            quilt_score += 2;
        }
        if name.contains("forge") {
            forge_score += 1;
        }

        if let Ok(file) = std::fs::File::open(&path) {
            if let Ok(mut jar) = zip::ZipArchive::new(file) {
                if jar.by_name("fabric.mod.json").is_ok() {
                    fabric_score += 4;
                }
                if jar.by_name("quilt.mod.json").is_ok() {
                    quilt_score += 4;
                }
                if jar.by_name("META-INF/mods.toml").is_ok() {
                    forge_score += 2;
                }
            }
        }
    }

    let kind = if neoforge_score > 0 && neoforge_score >= forge_score {
        LoaderKind::NeoForge
    } else if quilt_score > 0 && quilt_score >= fabric_score {
        LoaderKind::Quilt
    } else if fabric_score > 0 {
        LoaderKind::Fabric
    } else if forge_score > 0 {
        LoaderKind::Forge
    } else {
        return None;
    };

    let version = infer_loader_version_from_mods(root, kind).unwrap_or_default();
    Some((kind, version))
}

fn infer_minecraft_version_from_mods(root: &Path) -> Option<String> {
    let mods_dir = root.join("mods");
    if !mods_dir.exists() {
        return None;
    }

    let re = Regex::new(r"(?<!\d)(1\.\d{1,2}(?:\.\d{1,2})?)(?!\d)").ok()?;
    let mut counts: HashMap<String, usize> = HashMap::new();
    let entries = std::fs::read_dir(mods_dir).ok()?;
    for entry in entries.take(600).flatten() {
        let name = entry
            .file_name()
            .to_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !name.ends_with(".jar") {
            continue;
        }
        for cap in re.captures_iter(&name) {
            let version = cap
                .get(1)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            if !version.is_empty() {
                *counts.entry(version).or_insert(0) += 1;
            }
        }
    }

    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(version, _)| version)
}

fn is_probable_mc_version(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    Regex::new(r"^1\.\d{1,2}(?:\.\d{1,2})?$")
        .ok()
        .map(|re| re.is_match(trimmed))
        .unwrap_or(false)
}

fn infer_loader_version_from_mods(root: &Path, kind: LoaderKind) -> Option<String> {
    let mods_dir = root.join("mods");
    if !mods_dir.exists() {
        return None;
    }

    let entries = std::fs::read_dir(mods_dir).ok()?;
    let marker = match kind {
        LoaderKind::Fabric => "fabric-loader-",
        LoaderKind::Quilt => "quilt-loader-",
        _ => return None,
    };

    for entry in entries.flatten() {
        let name = entry
            .file_name()
            .to_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let Some(after) = name.split(marker).nth(1) else {
            continue;
        };
        let stem = after.strip_suffix(".jar").unwrap_or(after);
        let version = stem
            .split('-')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        if !version.is_empty() {
            return Some(version);
        }
    }

    None
}

async fn prepare_serverstarter_launch(
    root: &Path,
    vars: &HashMap<String, String>,
    pack_java_args: &[String],
) -> AppResult<Option<LaunchSpec>> {
    let use_ssj = vars
        .get("USE_SSJ")
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !use_ssj {
        return Ok(None);
    }

    let modloader = vars
        .get("MODLOADER")
        .map(|v| v.to_ascii_lowercase())
        .unwrap_or_default();
    let mc_version = vars.get("MINECRAFT_VERSION").cloned().unwrap_or_default();
    let loader_version = vars.get("MODLOADER_VERSION").cloned().unwrap_or_default();

    if modloader != "forge" && modloader != "neoforge" {
        return Ok(None);
    }
    if mc_version.trim().is_empty() || loader_version.trim().is_empty() {
        return Ok(None);
    }

    let ssj_version = vars
        .get("SERVERSTARTERJAR_VERSION")
        .cloned()
        .unwrap_or_else(|| "latest".to_string());
    ensure_serverstarter_jar(root, &ssj_version).await?;

    let mut args = Vec::new();
    if modloader == "forge" {
        let installer_url = format!(
            "https://files.minecraftforge.net/maven/net/minecraftforge/forge/{mc_version}-{loader_version}/forge-{mc_version}-{loader_version}-installer.jar"
        );
        args.push("--installer-force".to_string());
        args.push("--installer".to_string());
        args.push(installer_url);
        args.push("nogui".to_string());
    } else {
        args.push("--installer-force".to_string());
        args.push("--installer".to_string());
        args.push(loader_version);
        args.push("nogui".to_string());
    }

    let mut jvm_args = pack_java_args.to_vec();
    if modloader == "forge" {
        jvm_args.push("-Djava.security.manager=allow".to_string());
    }

    Ok(Some(LaunchSpec::Jar {
        jar: "server.jar".to_string(),
        jvm_args,
        args,
        skip_default_memory: has_heap_arg(pack_java_args),
    }))
}

async fn ensure_serverstarter_jar(root: &Path, version: &str) -> AppResult<()> {
    let target = root.join("server.jar");
    if target.exists() {
        return Ok(());
    }

    let client = http_client()?;
    let url = if version.eq_ignore_ascii_case("latest") {
        "https://github.com/neoforged/ServerStarterJar/releases/latest/download/server.jar"
            .to_string()
    } else {
        format!(
            "https://github.com/neoforged/ServerStarterJar/releases/download/{version}/server.jar"
        )
    };
    download_to_file(&client, &url, &target).await
}

async fn prepare_startscript_launch(root: &Path, java_bin: &str) -> AppResult<Option<LaunchSpec>> {
    let start_sh = root.join("startserver.sh");
    if !start_sh.exists() {
        return Ok(None);
    }

    let script = std::fs::read_to_string(&start_sh).map_err(AppError::internal)?;

    if let Some(neoforge_version) = extract_shell_assignment(&script, "NEOFORGE_VERSION") {
        return prepare_neoforge_version_launch(root, java_bin, &neoforge_version)
            .await
            .map(Some);
    }

    if let Some(forge_loader) = extract_shell_assignment(&script, "FORGE_VERSION")
        .or_else(|| extract_shell_assignment(&script, "MODLOADER_VERSION"))
    {
        let mc_version = extract_shell_assignment(&script, "MINECRAFT_VERSION");
        return prepare_forge_version_launch(root, java_bin, mc_version.as_deref(), &forge_loader)
            .await
            .map(Some);
    }

    Ok(None)
}

async fn prepare_neoforge_version_launch(
    root: &Path,
    java_bin: &str,
    neoforge_version: &str,
) -> AppResult<LaunchSpec> {
    let args_file = root.join(format!(
        "libraries/net/neoforged/neoforge/{neoforge_version}/unix_args.txt"
    ));

    if !args_file.exists() {
        let installer_name = format!("neoforge-{neoforge_version}-installer.jar");
        let installer_path = root.join(&installer_name);
        let installer_url = format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{neoforge_version}/{installer_name}"
        );
        let client = http_client()?;
        download_to_file(&client, &installer_url, &installer_path).await?;

        let status = Command::new(java_bin)
            .current_dir(root)
            .arg("-jar")
            .arg(&installer_name)
            .arg("-installServer")
            .status()
            .await
            .map_err(AppError::internal)?;
        if !status.success() {
            return Err(AppError::BadRequest(format!(
                "NeoForge installer failed for {neoforge_version}"
            )));
        }
    }

    if !args_file.exists() {
        return Err(AppError::BadRequest(format!(
            "NeoForge install did not generate unix_args.txt for version {neoforge_version}"
        )));
    }

    let user_args = root.join("user_jvm_args.txt");
    if !user_args.exists() {
        std::fs::write(&user_args, "").map_err(AppError::internal)?;
    }
    let skip_default_memory = file_has_heap_arg(&user_args)?;
    let rel = args_file.strip_prefix(root).map_err(AppError::internal)?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    Ok(LaunchSpec::RawArgs {
        args: vec![
            "@user_jvm_args.txt".to_string(),
            format!("@{rel}"),
            "nogui".to_string(),
        ],
        skip_default_memory,
    })
}

async fn prepare_forge_version_launch(
    root: &Path,
    java_bin: &str,
    mc_version: Option<&str>,
    forge_loader: &str,
) -> AppResult<LaunchSpec> {
    let forge_version = if forge_loader.contains('-') {
        forge_loader.to_string()
    } else {
        let mc = mc_version.ok_or_else(|| {
            AppError::BadRequest("Forge start script missing MINECRAFT_VERSION".to_string())
        })?;
        format!("{mc}-{forge_loader}")
    };

    let args_file = root.join(format!(
        "libraries/net/minecraftforge/forge/{forge_version}/unix_args.txt"
    ));
    if !args_file.exists() {
        install_forge(
            root,
            mc_version.unwrap_or_default(),
            &forge_version,
            java_bin,
        )
        .await?;
    }

    if args_file.exists() {
        let user_args = root.join("user_jvm_args.txt");
        if !user_args.exists() {
            std::fs::write(&user_args, "").map_err(AppError::internal)?;
        }
        let skip_default_memory = file_has_heap_arg(&user_args)?;
        let rel = args_file.strip_prefix(root).map_err(AppError::internal)?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        return Ok(LaunchSpec::RawArgs {
            args: vec![
                "@user_jvm_args.txt".to_string(),
                format!("@{rel}"),
                "nogui".to_string(),
            ],
            skip_default_memory,
        });
    }

    if root.join("server.jar").exists() {
        return Ok(LaunchSpec::default_jar());
    }

    Err(AppError::BadRequest(format!(
        "Forge install did not produce a launchable runtime for {forge_version}"
    )))
}

fn detect_unix_args_launch(
    root: &Path,
    pack_java_args: &[String],
) -> AppResult<Option<LaunchSpec>> {
    let candidates = [
        root.join("libraries/net/minecraftforge/forge"),
        root.join("libraries/net/neoforged/neoforge"),
    ];

    for base in candidates {
        if !base.exists() {
            continue;
        }
        if let Some(found) = find_file_named(&base, "unix_args.txt") {
            let rel = found.strip_prefix(root).map_err(AppError::internal)?;
            let rel = rel.to_string_lossy().replace('\\', "/");
            let mut args = pack_java_args.to_vec();
            args.push(format!("@{rel}"));
            args.push("nogui".to_string());
            return Ok(Some(LaunchSpec::RawArgs {
                args,
                skip_default_memory: has_heap_arg(pack_java_args),
            }));
        }
    }

    Ok(None)
}

fn parse_pack_java_args(vars: &HashMap<String, String>) -> Vec<String> {
    let raw = vars
        .get("JAVA_ARGS")
        .map(|s| s.trim().trim_matches('"'))
        .unwrap_or("");
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split_whitespace().map(|s| s.to_string()).collect()
}

fn has_heap_arg(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with("-Xmx") || arg.starts_with("-Xms"))
}

fn file_has_heap_arg(path: &Path) -> AppResult<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let content = std::fs::read_to_string(path).map_err(AppError::internal)?;
    Ok(content
        .split_whitespace()
        .any(|token| token.starts_with("-Xmx") || token.starts_with("-Xms")))
}

fn detect_required_java_from_text(script: &str) -> Option<u32> {
    let re = Regex::new(r"(?i)requires\s+java\s+([0-9]{1,2})").ok()?;
    let caps = re.captures(script)?;
    caps.get(1).and_then(|m| m.as_str().parse::<u32>().ok())
}

fn extract_shell_assignment(script: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    for line in script.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(raw) = trimmed.strip_prefix(&prefix) {
            let value = raw.trim().trim_matches('"').trim_matches('\'').to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

fn find_file_named(base: &Path, filename: &str) -> Option<PathBuf> {
    let mut stack = vec![base.to_path_buf()];
    while let Some(path) = stack.pop() {
        let entries = std::fs::read_dir(path).ok()?;
        for entry in entries {
            let entry = entry.ok()?;
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.file_name()
                .and_then(|v| v.to_str())
                .map(|v| v == filename)
                .unwrap_or(false)
            {
                return Some(p);
            }
        }
    }
    None
}

fn read_variables(path: &Path) -> AppResult<HashMap<String, String>> {
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let content = std::fs::read_to_string(path).map_err(AppError::internal)?;
    let mut out = HashMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let value = raw_value.trim().trim_matches('"').to_string();
        out.insert(key.to_string(), value);
    }
    Ok(out)
}

fn find_root_launch_jar(root: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut best: Option<(i32, PathBuf)> = None;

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
        if !name.ends_with(".jar") {
            continue;
        }
        if name.contains("installer") || name.contains("client") {
            continue;
        }

        let mut score = 1;
        if name.contains("server") {
            score += 20;
        }
        if name.contains("forge") || name.contains("fabric") || name.contains("quilt") {
            score += 10;
        }
        if name.contains("shim") || name.contains("launcher") {
            score += 5;
        }

        match &best {
            Some((best_score, _)) if *best_score >= score => {}
            _ => best = Some((score, path)),
        }
    }

    best.map(|(_, path)| path)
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
struct QuiltLoaderVersion {
    version: String,
    stable: bool,
}

async fn latest_fabric_loader_version(mc_version: &str) -> AppResult<String> {
    let client = http_client()?;
    let entries: Vec<FabricLoaderEntry> = client
        .get(format!(
            "https://meta.fabricmc.net/v2/versions/loader/{mc_version}"
        ))
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    if let Some(stable) = entries.iter().find(|e| e.loader.stable) {
        return Ok(stable.loader.version.clone());
    }
    entries
        .first()
        .map(|e| e.loader.version.clone())
        .ok_or_else(|| {
            AppError::BadRequest(format!(
                "No Fabric loader versions found for Minecraft {mc_version}"
            ))
        })
}

async fn latest_quilt_loader_version() -> AppResult<String> {
    let client = http_client()?;
    let entries: Vec<QuiltLoaderVersion> = client
        .get("https://meta.quiltmc.org/v3/versions/loader")
        .send()
        .await
        .map_err(AppError::internal)?
        .error_for_status()
        .map_err(AppError::internal)?
        .json()
        .await
        .map_err(AppError::internal)?;

    if let Some(stable) = entries.iter().find(|e| e.stable) {
        return Ok(stable.version.clone());
    }
    entries
        .first()
        .map(|e| e.version.clone())
        .ok_or_else(|| AppError::BadRequest("No Quilt loader versions found".to_string()))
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

async fn install_quilt(root: &Path, mc_version: &str, loader_version: &str) -> AppResult<()> {
    let client = http_client()?;
    let url = format!(
        "https://meta.quiltmc.org/v3/versions/loader/{mc_version}/{loader_version}/server/jar"
    );
    download_to_file(&client, &url, &root.join("server.jar"))
        .await
        .map_err(|_| {
            AppError::BadRequest(format!(
                "Could not download Quilt server jar for Minecraft {mc_version} and loader {loader_version}"
            ))
        })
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
