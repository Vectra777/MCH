# mch Architecture

## Components
- `mch` CLI
  - bootstrap data dir/migrations (`init`)
  - run daemon (`run`)
  - read audit logs (`logs`)
  - optional direct server insertion (`add-server`)
- `mchd` daemon
  - Axum REST API + websocket event transport
  - authentication + authorization
  - SQLite persistence (`sqlx` migrations)
  - process supervision and runtime metrics capture
  - modpack/backups subsystem
- `mch-web` SPA
  - first-run flow, login, dashboard, server detail
  - websocket-driven live console + metric updates

## Runtime Data Flow
1. Browser calls `/api/bootstrap/status`.
2. If no admin: `/api/bootstrap/admin` creates first admin.
3. User logs in via `/api/auth/login`, receives JWT.
4. Dashboard CRUD calls `/api/servers`.
5. Server controls call `/api/servers/{id}/start|stop|restart|kill`.
6. Supervisor emits events to websocket subscribers on `/api/ws/servers/{id}`.
7. Metrics loop writes to `metrics` table and broadcasts `metrics` WS events.
8. Console parsing updates player state and player stats table.

## Security
- Admin-only JWT auth guard on management routes.
- Argon2id password hash.
- Login rate limiting per `(ip, username)`.
- Zip extraction path sanitization.
- Restricted command control path: only Minecraft stdin commands.
- Audit trail for logins and sensitive actions.
