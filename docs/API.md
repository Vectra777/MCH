# REST API

Base path: `/api`

## Public
- `GET /health`
- `GET /bootstrap/status`
- `POST /bootstrap/admin`
- `POST /auth/login`
- `GET /catalog/versions`
- `GET /ws/servers/{id}?token=<jwt>` (websocket)

## Authenticated (Bearer JWT)
- `GET /auth/session`
- `GET /servers`
- `POST /servers`
- `GET /servers/{id}`
- `PATCH /servers/{id}`
- `POST /servers/{id}/start`
- `POST /servers/{id}/stop`
- `POST /servers/{id}/restart`
- `POST /servers/{id}/kill`
- `POST /servers/{id}/command`
- `GET /servers/{id}/metrics?minutes=60`
- `GET /servers/{id}/players`
- `POST /servers/{id}/import/zip` (multipart field `file`)
- `POST /servers/{id}/modrinth/resolve`
- `POST /servers/{id}/modrinth/fetch`
- `POST /servers/{id}/backup`
- `GET /servers/{id}/backup`
- `POST /servers/{id}/restore/{name}`
- `GET /audit`

## WebSocket Message Types
Envelope: `WsServerEvent` (`type` + `payload`)
- `console_line`
- `state_change`
- `metrics`
- `snapshot`
- `error`

## Auth model
- Password hash: Argon2id.
- Session model: JWT Bearer tokens (no cookie CSRF surface).
