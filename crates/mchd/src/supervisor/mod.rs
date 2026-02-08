use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use chrono::Utc;
use mch_core::{
    ConsoleLineEvent, MetricPoint, ServerDetails, ServerState, StateChangeEvent, WsServerEvent,
};
use parking_lot::Mutex;
use regex::Regex;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use sysinfo::{Pid, System};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::{broadcast, mpsc},
};
use tracing::{error, info, warn};

use crate::{
    config::AppConfig,
    db,
    error::{AppError, AppResult},
    java, provisioning, server_props,
};

#[derive(Clone)]
pub struct Supervisor {
    pool: SqlitePool,
    cfg: AppConfig,
    running: Arc<Mutex<HashMap<i64, RunningServer>>>,
    broadcast_by_server: Arc<Mutex<HashMap<i64, broadcast::Sender<WsServerEvent>>>>,
    history_by_server: Arc<Mutex<HashMap<i64, VecDeque<ConsoleLineEvent>>>>,
}

#[derive(Clone)]
struct RunningServer {
    child: Arc<tokio::sync::Mutex<Child>>,
    stdin_tx: mpsc::Sender<String>,
    snapshot: Arc<Mutex<RuntimeSnapshot>>,
    pid: u32,
    server_port: u16,
}

#[derive(Debug)]
struct RuntimeSnapshot {
    tps: Option<f32>,
    mspt: Option<f32>,
    players_online: Option<i32>,
    online_player_names: HashSet<String>,
}

impl Supervisor {
    pub fn new(pool: SqlitePool, cfg: AppConfig) -> Self {
        Self {
            pool,
            cfg,
            running: Arc::new(Mutex::new(HashMap::new())),
            broadcast_by_server: Arc::new(Mutex::new(HashMap::new())),
            history_by_server: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn subscribe(&self, server_id: i64) -> broadcast::Receiver<WsServerEvent> {
        self.sender(server_id).subscribe()
    }

    pub fn history(&self, server_id: i64, limit: usize) -> Vec<ConsoleLineEvent> {
        self.history_by_server
            .lock()
            .get(&server_id)
            .map(|buf| buf.iter().rev().take(limit).cloned().collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .rev()
            .collect()
    }

    pub fn is_running(&self, server_id: i64) -> bool {
        self.running.lock().contains_key(&server_id)
    }

    fn sender(&self, server_id: i64) -> broadcast::Sender<WsServerEvent> {
        if let Some(tx) = self.broadcast_by_server.lock().get(&server_id).cloned() {
            return tx;
        }
        let (tx, _) = broadcast::channel(1024);
        self.broadcast_by_server
            .lock()
            .insert(server_id, tx.clone());
        tx
    }

    async fn set_state_and_broadcast(
        &self,
        server_id: i64,
        state: ServerState,
        reason: &str,
    ) -> AppResult<()> {
        db::set_server_state(&self.pool, server_id, state).await?;
        let event = WsServerEvent::StateChange(StateChangeEvent {
            server_id,
            state,
            reason: reason.to_string(),
            ts: Utc::now(),
        });
        let _ = self.sender(server_id).send(event);
        Ok(())
    }

    pub async fn start(&self, server: ServerDetails) -> AppResult<()> {
        if self.running.lock().contains_key(&server.id) {
            return Err(AppError::Conflict("Server is already running".to_string()));
        }

        let server_port = u16::try_from(server.server_port).map_err(|_| {
            AppError::BadRequest(format!(
                "Server {} has invalid port {}",
                server.id, server.server_port
            ))
        })?;
        self.validate_port_available(server.id, server_port)?;

        self.set_state_and_broadcast(server.id, ServerState::Starting, "starting")
            .await?;

        std::fs::create_dir_all(&server.root_dir)
            .map_err(|e| AppError::internal(format!("create server dir failed: {e}")))?;

        if server.eula_accepted {
            let eula_path = PathBuf::from(&server.root_dir).join("eula.txt");
            std::fs::write(eula_path, "eula=true\n")
                .map_err(|e| AppError::internal(format!("write eula failed: {e}")))?;
        }
        server_props::ensure_server_port(PathBuf::from(&server.root_dir).as_path(), server_port)?;

        let java_cmd = if let Some(custom) = server
            .java_path
            .clone()
            .or_else(|| self.cfg.default_java_path.clone())
        {
            custom
        } else {
            let inferred_modpack_major = if server.server_type == mch_core::ServerType::Modpack {
                provisioning::infer_modpack_java_major(PathBuf::from(&server.root_dir).as_path())
                    .ok()
                    .flatten()
            } else {
                None
            };

            let java_path = if let Some(major) = inferred_modpack_major {
                java::resolve_java_binary_major(&self.cfg, major).await?
            } else {
                java::resolve_java_binary(&self.cfg, &server.mc_version).await?
            };

            java_path.to_string_lossy().to_string()
        };

        let launch = provisioning::ensure_server_runtime_files(&server, &java_cmd).await?;

        let mut cmd = Command::new(java_cmd);
        cmd.current_dir(&server.root_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(args) = &server.jvm_args {
            for token in args.split_whitespace() {
                cmd.arg(token);
            }
        }

        match launch {
            provisioning::LaunchSpec::Jar {
                jar,
                jvm_args,
                args,
                skip_default_memory,
            } => {
                if !skip_default_memory {
                    cmd.arg(format!("-Xms{}M", server.min_mem_mb));
                    cmd.arg(format!("-Xmx{}M", server.max_mem_mb));
                }
                for arg in jvm_args {
                    cmd.arg(arg);
                }
                cmd.arg("-jar").arg(jar);
                for arg in args {
                    cmd.arg(arg);
                }
            }
            provisioning::LaunchSpec::RawArgs {
                args,
                skip_default_memory,
            } => {
                if !skip_default_memory {
                    cmd.arg(format!("-Xms{}M", server.min_mem_mb));
                    cmd.arg(format!("-Xmx{}M", server.max_mem_mb));
                }
                for arg in args {
                    cmd.arg(arg);
                }
            }
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::internal(format!("spawn failed: {e}")))?;

        let pid = child.id().unwrap_or_default();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stdin = child.stdin.take();

        let child = Arc::new(tokio::sync::Mutex::new(child));
        let (stdin_tx, mut stdin_rx) = mpsc::channel::<String>(256);

        let snapshot = Arc::new(Mutex::new(RuntimeSnapshot {
            tps: None,
            mspt: None,
            players_online: Some(0),
            online_player_names: HashSet::new(),
        }));

        if let Some(mut stdin_pipe) = stdin {
            tokio::spawn(async move {
                while let Some(cmd) = stdin_rx.recv().await {
                    if stdin_pipe.write_all(cmd.as_bytes()).await.is_err() {
                        break;
                    }
                    if stdin_pipe.write_all(b"\n").await.is_err() {
                        break;
                    }
                    let _ = stdin_pipe.flush().await;
                }
            });
        }

        let ctx = ParseContext {
            server_id: server.id,
            sender: self.sender(server.id),
            history: self.history_by_server.clone(),
            snapshot: snapshot.clone(),
            pool: self.pool.clone(),
        };

        if let Some(out) = stdout {
            tokio::spawn(read_stream("stdout", out, ctx.clone()));
        }
        if let Some(err) = stderr {
            tokio::spawn(read_stream("stderr", err, ctx.clone()));
        }

        let running = RunningServer {
            child: child.clone(),
            stdin_tx,
            snapshot: snapshot.clone(),
            pid,
            server_port,
        };
        self.running.lock().insert(server.id, running.clone());

        self.spawn_metrics_loop(server.id, running.clone());
        self.spawn_exit_monitor(server.id, running);

        self.set_state_and_broadcast(server.id, ServerState::Running, "running")
            .await?;
        info!(server_id = server.id, "server started");
        Ok(())
    }

    fn validate_port_available(&self, server_id: i64, server_port: u16) -> AppResult<()> {
        if self
            .running
            .lock()
            .iter()
            .any(|(id, running)| *id != server_id && running.server_port == server_port)
        {
            return Err(AppError::Conflict(format!(
                "Port {server_port} is already used by another managed server"
            )));
        }

        if std::net::TcpListener::bind(("0.0.0.0", server_port)).is_err() {
            return Err(AppError::Conflict(format!(
                "Port {server_port} is already in use on this host"
            )));
        }
        Ok(())
    }

    pub async fn stop(&self, server_id: i64) -> AppResult<()> {
        let Some(r) = self.running.lock().get(&server_id).cloned() else {
            return Err(AppError::Conflict("Server is not running".to_string()));
        };

        self.set_state_and_broadcast(server_id, ServerState::Stopping, "stop requested")
            .await?;
        r.stdin_tx
            .send("stop".to_string())
            .await
            .map_err(|_| AppError::Conflict("Server stdin is closed".to_string()))?;
        Ok(())
    }

    pub async fn restart(&self, server: ServerDetails) -> AppResult<()> {
        let _ = self.stop(server.id).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        self.start(server).await
    }

    pub async fn kill(&self, server_id: i64) -> AppResult<()> {
        let Some(r) = self.running.lock().get(&server_id).cloned() else {
            return Err(AppError::Conflict("Server is not running".to_string()));
        };
        let mut child = r.child.lock().await;
        child
            .kill()
            .await
            .map_err(|e| AppError::internal(format!("kill failed: {e}")))?;
        Ok(())
    }

    pub async fn send_command(&self, server_id: i64, command: String) -> AppResult<()> {
        let Some(r) = self.running.lock().get(&server_id).cloned() else {
            return Err(AppError::Conflict("Server is not running".to_string()));
        };
        r.stdin_tx
            .send(command)
            .await
            .map_err(|_| AppError::Conflict("Server stdin is closed".to_string()))
    }

    fn spawn_exit_monitor(&self, server_id: i64, running: RunningServer) {
        let supervisor = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let status = {
                    let mut child = running.child.lock().await;
                    child.try_wait()
                };

                match status {
                    Ok(Some(exit)) => {
                        supervisor.running.lock().remove(&server_id);
                        let state = if exit.success() {
                            ServerState::Stopped
                        } else {
                            ServerState::Crashed
                        };
                        let reason = format!("process exited: {exit}");
                        if let Err(e) = supervisor
                            .set_state_and_broadcast(server_id, state, &reason)
                            .await
                        {
                            error!(server_id, error = %e, "failed to set exit state");
                        }
                        break;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        error!(server_id, error = %e, "try_wait failed");
                        break;
                    }
                }
            }
        });
    }

    fn spawn_metrics_loop(&self, server_id: i64, running: RunningServer) {
        let pool = self.pool.clone();
        let tx = self.sender(server_id);
        tokio::spawn(async move {
            let mut sys = System::new_all();
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;

                {
                    let mut child = running.child.lock().await;
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) => {}
                        Err(e) => {
                            warn!(server_id, error = %e, "metrics loop try_wait failed");
                            break;
                        }
                    }
                }

                let pid = Pid::from_u32(running.pid);
                sys.refresh_all();
                let process = sys.process(pid);
                let cpu_count = sys.cpus().len().max(1) as f32;

                let (mem, cpu) = if let Some(p) = process {
                    (
                        Some((p.memory() / (1024 * 1024)) as i64),
                        Some((p.cpu_usage() / cpu_count).clamp(0.0, 100.0)),
                    )
                } else {
                    (None, None)
                };

                let (tps, mspt, players_online) = {
                    let snapshot = running.snapshot.lock();
                    (snapshot.tps, snapshot.mspt, snapshot.players_online)
                };
                let point = MetricPoint {
                    server_id,
                    timestamp: Utc::now(),
                    tps,
                    mspt,
                    players: players_online,
                    mem_used_mb: mem,
                    cpu_pct: cpu,
                };

                if let Err(e) = db::insert_metric(&pool, &point).await {
                    warn!(server_id, error = %e, "insert metric failed");
                }
                let _ = tx.send(WsServerEvent::Metrics(point));
            }
        });
    }
}

#[derive(Clone)]
struct ParseContext {
    server_id: i64,
    sender: broadcast::Sender<WsServerEvent>,
    history: Arc<Mutex<HashMap<i64, VecDeque<ConsoleLineEvent>>>>,
    snapshot: Arc<Mutex<RuntimeSnapshot>>,
    pool: SqlitePool,
}

async fn read_stream<T>(stream_name: &str, source: T, ctx: ParseContext)
where
    T: tokio::io::AsyncRead + Unpin,
{
    let tps_re = Regex::new(r"TPS from last 1m, 5m, 15m:\s*([0-9]+(?:\.[0-9]+)?)").unwrap();
    let mspt_re = Regex::new(r"Mean tick time:\s*([0-9]+(?:\.[0-9]+)?)\s*ms").unwrap();

    let mut lines = BufReader::new(source).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let level = if line.contains("[ERROR]") {
            "ERROR"
        } else if line.contains("[WARN]") {
            "WARN"
        } else {
            "INFO"
        };

        let event = ConsoleLineEvent {
            server_id: ctx.server_id,
            ts: Utc::now(),
            stream: stream_name.to_string(),
            level: level.to_string(),
            line: line.clone(),
        };

        {
            let mut history = ctx.history.lock();
            let buf = history.entry(ctx.server_id).or_default();
            buf.push_back(event.clone());
            while buf.len() > 2000 {
                buf.pop_front();
            }
        }

        parse_line(&ctx, &line, &tps_re, &mspt_re).await;
        let _ = ctx.sender.send(WsServerEvent::ConsoleLine(event));
    }
}

async fn parse_line(ctx: &ParseContext, line: &str, tps_re: &Regex, mspt_re: &Regex) {
    if let Some(cap) = tps_re.captures(line) {
        if let Ok(value) = cap[1].parse::<f32>() {
            ctx.snapshot.lock().tps = Some(value);
        }
    }
    if let Some(cap) = mspt_re.captures(line) {
        if let Ok(value) = cap[1].parse::<f32>() {
            ctx.snapshot.lock().mspt = Some(value);
        }
    }

    if line.contains(" joined the game") {
        let prefix = line.split(" joined the game").next().unwrap_or_default();
        let player = prefix.split(' ').last().unwrap_or("unknown").to_string();
        {
            let mut snapshot = ctx.snapshot.lock();
            snapshot.online_player_names.insert(player.clone());
            snapshot.players_online = Some(snapshot.online_player_names.len() as i32);
        }
        upsert_player_seen(&ctx.pool, ctx.server_id, &player).await;
    }

    if line.contains(" left the game") {
        let prefix = line.split(" left the game").next().unwrap_or_default();
        let player = prefix.split(' ').last().unwrap_or("unknown").to_string();
        {
            let mut snapshot = ctx.snapshot.lock();
            snapshot.online_player_names.remove(&player);
            snapshot.players_online = Some(snapshot.online_player_names.len() as i32);
        }
        upsert_player_seen(&ctx.pool, ctx.server_id, &player).await;
    }

    if line.contains("There are") && line.contains("players online") {
        if let Some(value) = parse_players_from_list(line) {
            ctx.snapshot.lock().players_online = Some(value);
        }
    }
}

fn parse_players_from_list(line: &str) -> Option<i32> {
    // Example: There are 2 of a max of 20 players online
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for pair in tokens.windows(2) {
        if pair[0] == "are" {
            if let Ok(v) = pair[1].parse::<i32>() {
                return Some(v);
            }
        }
    }
    None
}

async fn upsert_player_seen(pool: &SqlitePool, server_id: i64, name: &str) {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    let digest = hasher.finalize();
    let player_uuid = format!("{:x}", digest);

    let player = mch_core::PlayerStat {
        server_id,
        player_uuid,
        name: name.to_string(),
        last_seen: Utc::now(),
        playtime_estimate_secs: 0,
    };

    if let Err(e) = db::upsert_player(pool, &player).await {
        warn!(server_id, error = %e, "upsert player failed");
    }
}

#[cfg(test)]
mod tests {
    use super::parse_players_from_list;
    use tokio::process::Command;

    #[test]
    fn list_parser_works() {
        let line = "[Server thread/INFO]: There are 2 of a max of 20 players online: foo, bar";
        assert_eq!(parse_players_from_list(line), Some(2));
    }

    #[tokio::test]
    async fn process_lifecycle_can_be_controlled() {
        let mut child = if cfg!(windows) {
            let mut cmd = Command::new("cmd");
            cmd.args(["/C", "ping -n 6 127.0.0.1 > NUL"]);
            cmd
        } else {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "sleep 5"]);
            cmd
        }
        .spawn()
        .expect("spawn child");

        assert!(child.try_wait().expect("try_wait").is_none());
        child.kill().await.expect("kill");
        let _ = child.wait().await.expect("wait");
    }
}
