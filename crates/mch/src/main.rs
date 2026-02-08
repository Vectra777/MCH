use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use mch_core::{CreateServerRequest, LoaderKind, ServerType};
use mchd::{config::AppConfig, db, run_daemon, server_props};
use sqlx::sqlite::SqlitePoolOptions;

#[derive(Debug, Parser)]
#[command(name = "mch", version, about = "Minecraft host control")]
struct Cli {
    #[arg(long, env = "MCH_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Init,
    Run,
    Logs {
        #[arg(long, default_value_t = 100)]
        limit: i64,
    },
    AddServer {
        #[arg(long)]
        name: String,
        #[arg(long)]
        mc_version: String,
        #[arg(long, default_value = "vanilla")]
        server_type: String,
        #[arg(long)]
        loader: Option<String>,
        #[arg(long)]
        loader_version: Option<String>,
        #[arg(long, default_value_t = 1024)]
        min_mem_mb: i64,
        #[arg(long, default_value_t = 2048)]
        max_mem_mb: i64,
        #[arg(long)]
        java_path: Option<String>,
        #[arg(long)]
        jvm_args: Option<String>,
        #[arg(long, default_value_t = true)]
        eula: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mch=info,mchd=info".into()),
        )
        .init();

    let cli = Cli::parse();
    let mut cfg = AppConfig::from_env();
    if let Some(data_dir) = cli.data_dir {
        cfg.data_dir = data_dir;
    }

    match cli.command {
        Command::Init => {
            cfg.ensure_dirs().context("create data dirs")?;
            let pool = db::init_pool(&cfg).await?;
            db::migrate(&pool).await?;
            println!("Initialized mch data dir at {}", cfg.data_dir.display());
        }
        Command::Run => {
            run_daemon(cfg).await?;
        }
        Command::Logs { limit } => {
            cfg.ensure_dirs().context("create data dirs")?;
            let pool = SqlitePoolOptions::new()
                .connect(&cfg.db_url())
                .await
                .context("open sqlite")?;
            let entries = db::list_audit(&pool, limit).await?;
            for e in entries {
                println!(
                    "{} | user={:?} | {} | {} | {}",
                    e.created_at, e.actor_user_id, e.action, e.target, e.detail
                );
            }
        }
        Command::AddServer {
            name,
            mc_version,
            server_type,
            loader,
            loader_version,
            min_mem_mb,
            max_mem_mb,
            java_path,
            jvm_args,
            eula,
        } => {
            cfg.ensure_dirs().context("create data dirs")?;
            let pool = db::init_pool(&cfg).await?;
            db::migrate(&pool).await?;

            let server_type = parse_server_type(&server_type)?;
            let loader = match loader {
                Some(v) => Some(parse_loader(&v)?),
                None => None,
            };

            let req = CreateServerRequest {
                name: name.clone(),
                server_type,
                mc_version,
                loader,
                loader_version,
                java_path,
                min_mem_mb,
                max_mem_mb,
                jvm_args,
                eula_accepted: eula,
            };
            mch_core::validation::validate_server_request(&req).map_err(anyhow::Error::msg)?;

            let slug = mchd::security::safe_server_slug(&name);
            let root =
                cfg.servers_dir()
                    .join(format!("{}-{}", slug, chrono::Utc::now().timestamp()));
            std::fs::create_dir_all(&root)?;
            let used = db::used_server_ports(&pool).await?;
            let start = cfg.server_port_start.min(cfg.server_port_end);
            let end = cfg.server_port_start.max(cfg.server_port_end);
            let server_port = (start..=end)
                .find(|port| !used.contains(port))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "no available server ports in range {start}-{end}; set MCH_SERVER_PORT_START/MCH_SERVER_PORT_END"
                    )
                })?;

            server_props::ensure_server_port(&root, server_port)
                .context("write server.properties")?;
            let server =
                db::insert_server(&pool, &req, &root.to_string_lossy(), server_port).await?;
            println!("Added server {} with id {}", server.name, server.id);
        }
    }

    Ok(())
}

fn parse_server_type(v: &str) -> anyhow::Result<ServerType> {
    match v.to_ascii_lowercase().as_str() {
        "vanilla" | "normal" => Ok(ServerType::Vanilla),
        "spigot" => Ok(ServerType::Spigot),
        "paper" => Ok(ServerType::Paper),
        "modded" => Ok(ServerType::Modded),
        "modpack" => Ok(ServerType::Modpack),
        _ => anyhow::bail!("invalid server type: {v}"),
    }
}

fn parse_loader(v: &str) -> anyhow::Result<LoaderKind> {
    match v.to_ascii_lowercase().as_str() {
        "fabric" => Ok(LoaderKind::Fabric),
        "forge" => Ok(LoaderKind::Forge),
        "neoforge" => Ok(LoaderKind::NeoForge),
        "quilt" => Ok(LoaderKind::Quilt),
        _ => anyhow::bail!("invalid loader: {v}"),
    }
}
