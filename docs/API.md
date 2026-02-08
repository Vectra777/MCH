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
- `DELETE /servers/{id}` (deletes server row + server files + backups)
- `GET /servers/{id}/config/server-properties`
- `PUT /servers/{id}/config/server-properties` (`{ "content": "<server.properties text>" }`)
- `POST /servers/{id}/start`
- `POST /servers/{id}/stop`
- `POST /servers/{id}/restart`
- `POST /servers/{id}/kill`
- `POST /servers/{id}/command`
- `GET /servers/{id}/metrics?minutes=60`
- `GET /servers/{id}/players`
- `POST /servers/{id}/import/zip` (multipart field `file`, supports `.zip` and `.mrpack`)
- `POST /servers/{id}/import/url` (`{ "url": "https://.../server-pack.zip|.mrpack" }`)
- `POST /servers/{id}/modrinth/resolve`
- `POST /servers/{id}/modrinth/fetch`
- `POST /servers/{id}/curseforge/fetch` (`{ "source": "<curseforge-link-or-zip-url>" }`)
- `POST /servers/{id}/backup`
- `GET /servers/{id}/backup`
- `POST /servers/{id}/restore/{name}`
- `GET /audit`

## Server Porting and Connect Address
- `POST /servers` auto-assigns `server_port` from `MCH_SERVER_PORT_START..MCH_SERVER_PORT_END` (default `25565..25665`).
- `GET /servers` and `GET /servers/{id}` include:
  - `server_port`: numeric Minecraft port assigned to the server.
  - `public_connect_addr`: optional `<host>:<port>` computed from `MCH_PUBLIC_HOST` + `server_port`.
- `POST /servers/{id}/start` validates that `server_port` is free on host and rejects conflicts with HTTP `409`.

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
