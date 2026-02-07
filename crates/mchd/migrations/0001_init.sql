PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS users (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  username TEXT NOT NULL UNIQUE,
  password_hash TEXT NOT NULL,
  role TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS servers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  server_type TEXT NOT NULL,
  mc_version TEXT NOT NULL,
  loader TEXT,
  loader_version TEXT,
  java_path TEXT,
  min_mem_mb INTEGER NOT NULL,
  max_mem_mb INTEGER NOT NULL,
  jvm_args TEXT,
  eula_accepted INTEGER NOT NULL,
  root_dir TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'stopped',
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS metrics (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  server_id INTEGER NOT NULL,
  timestamp TEXT NOT NULL,
  tps REAL,
  mspt REAL,
  players INTEGER,
  mem_used_mb INTEGER,
  cpu_pct REAL,
  FOREIGN KEY(server_id) REFERENCES servers(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_metrics_server_time ON metrics(server_id, timestamp);

CREATE TABLE IF NOT EXISTS player_stats (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  server_id INTEGER NOT NULL,
  player_uuid TEXT NOT NULL,
  name TEXT NOT NULL,
  last_seen TEXT NOT NULL,
  playtime_estimate_secs INTEGER NOT NULL DEFAULT 0,
  FOREIGN KEY(server_id) REFERENCES servers(id) ON DELETE CASCADE,
  UNIQUE(server_id, player_uuid)
);

CREATE TABLE IF NOT EXISTS audit_logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  actor_user_id INTEGER,
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  detail TEXT NOT NULL,
  created_at TEXT NOT NULL,
  FOREIGN KEY(actor_user_id) REFERENCES users(id) ON DELETE SET NULL
);
