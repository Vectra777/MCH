# mch

`mch` is a pure-Rust Minecraft server manager with a daemon (`mchd`), Rust CLI (`mch`), and Rust SPA dashboard (`mch-web` via Leptos + WASM).

## Features (implemented core)
- First-run admin bootstrap flow (`Create Admin`) and login.
- JWT-based auth with Argon2id password hashing and login rate limiting.
- Multi-server CRUD for Vanilla, Spigot, Paper, Modded (Fabric/Forge/NeoForge/Quilt), and Modpack.
- Dynamic version and loader catalogs fetched from upstream APIs (Mojang, Paper, Fabric, Forge metadata, etc., with fallback cache/defaults).
- Process supervisor for server start/stop/restart/kill and stdin command injection.
- Live websocket stream for console/state/metrics with console scrollback.
- Metrics persistence (CPU, memory + parsed TPS/MSPT/players when available).
- Auto-provision server runtime files on first start (`server.jar`) for Vanilla/Paper/Spigot/Fabric and best-effort Forge installer flow.
- Automatic Java runtime selection/download with local cache reuse (`data/java/*`) based on Minecraft version mapping.
- Modpack handling:
  - ZIP import/extract with path traversal protection.
  - Modrinth resolve/fetch provider implementation.
  - CurseForge link install support (direct ZIP links always; API-assisted file URL resolution when `MCH_CURSEFORGE_API_KEY` is set).
- Backups create/list/restore.
- Audit logs for auth and admin operations.

## Workspace
- `crates/mch-core`: shared models, API DTOs, validation.
- `crates/mchd`: Axum daemon API + supervisor + persistence.
- `crates/mch`: CLI (`init`, `run`, `logs`, `add-server`).
- `crates/mch-web`: Leptos SPA (WASM, Trunk build).

## Build / Run (Linux)
1. `cargo run -p mch -- --data-dir ./data init`
2. Build web UI:
   - `cargo install trunk`
   - `cd crates/mch-web && trunk build --release`
3. Start daemon:
   - `MCH_DATA_DIR=./data MCH_WEB_DIST=./crates/mch-web/dist cargo run -p mch -- run`
4. Open `http://127.0.0.1:3030`.

## Build / Run (Windows PowerShell)
1. `cargo run -p mch -- --data-dir .\data init`
2. Build web UI:
   - `cargo install trunk`
   - `cd crates\mch-web; trunk build --release`
3. Start daemon:
   - `$env:MCH_DATA_DIR=".\data"`
   - `$env:MCH_WEB_DIST=".\crates\mch-web\dist"`
   - `cargo run -p mch -- run`
4. Open `http://127.0.0.1:3030`.

## Docker
1. Build and start:
   - `docker compose up -d --build`
2. Open `http://127.0.0.1:3030`.
3. Data persists in `./data` (mounted to `/app/data` in container).
4. Stop:
   - `docker compose down`

Notes:
- Set a real secret: `MCH_JWT_SECRET`.
- `docker-compose.yml` maps a default Minecraft port range `25565-25585`; adjust for your server count.

## Notes
- Configure `MCH_JWT_SECRET` in production.
- Set `MCH_CURSEFORGE_API_KEY` to enable robust CurseForge file-page resolution.
- Server directories live under `<data>/servers`.
- Backups live under `<data>/backups/<server_id>`.
- `server.jar` is expected in each server root for launch; install scripts/providers can place server files there.

## Docs
- Architecture: `docs/ARCHITECTURE.md`
- API + WS contract: `docs/API.md`
