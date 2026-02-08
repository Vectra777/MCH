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

## Docker + Tailscale (Private Remote Access)
1. Create `.env`:
   - `cp .env.example .env`
   - Set:
     - `TS_AUTHKEY` (Tailscale auth key for this node)
     - `MCH_JWT_SECRET` (long random string)
     - `MCH_PUBLIC_HOST` (usually `<TS_HOSTNAME>.<tailnet>.ts.net`)
2. Start Tailscale first:
   - `docker compose up -d tailscale`
   - `docker compose logs -f tailscale`
   - Wait for `Serve started and running in the background`.
3. Start `mch`:
   - `docker compose up -d --force-recreate mch`
4. Verify:
   - `docker exec -it mch-tailscale tailscale status`
   - `docker exec -it mch-tailscale tailscale serve status`
5. Open dashboard:
   - Tailnet URL from logs, for example: `https://mch.tail226263.ts.net/`
6. Optional local-only access on host:
   - `http://127.0.0.1:3030`
7. Stop:
   - `docker compose down`

Client access model:
- This is private access over Tailscale (WireGuard overlay).
- Any device that needs access must be logged into your Tailscale tailnet (or explicitly shared access).

Notes:
- Dashboard is bound to `127.0.0.1` inside the shared network namespace and published privately via Tailscale (`tailscale serve https`).
- Data persists in Docker volumes: `mch-data` and `tailscale-state`.
- Server cards/details display `Public: <host>:<port>` using `MCH_PUBLIC_HOST` and auto-assigned per-server ports.
- Port allocation range is configurable with `MCH_SERVER_PORT_START` and `MCH_SERVER_PORT_END` (defaults `25565..25665`).
- Tailscale runs in userspace networking mode in Compose, so `/dev/net/tun` and kernel module access are not required.

Common troubleshooting:
- `can't open '/tailscale-entrypoint.sh': Permission denied` on Fedora/SELinux:
  - ensure the compose mount uses `:Z` (already configured)
  - run `sudo chcon -Rt svirt_sandbox_file_t ./docker` once if needed
- `cannot join network namespace ... container is restarting`:
  - tailscale container is unhealthy; fix tailscale first, then restart `mch`
- `dial tcp 127.0.0.1:3030: connect: connection refused` from tailscale logs:
  - restart `mch` after tailscale is healthy:
    - `docker compose up -d --force-recreate mch`

## Notes
- Configure `MCH_JWT_SECRET` in production.
- Set `MCH_CURSEFORGE_API_KEY` to enable robust CurseForge file-page resolution.
- Server directories live under `<data>/servers`.
- Backups live under `<data>/backups/<server_id>`.
- `server.jar` is expected in each server root for launch; install scripts/providers can place server files there.

## Docs
- Architecture: `docs/ARCHITECTURE.md`
- API + WS contract: `docs/API.md`
