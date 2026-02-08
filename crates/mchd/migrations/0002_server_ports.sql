ALTER TABLE servers ADD COLUMN server_port INTEGER NOT NULL DEFAULT 25565;

WITH ordered AS (
  SELECT id, (25564 + ROW_NUMBER() OVER (ORDER BY id)) AS assigned_port
  FROM servers
)
UPDATE servers
SET server_port = (
  SELECT assigned_port
  FROM ordered
  WHERE ordered.id = servers.id
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_servers_server_port ON servers(server_port);
