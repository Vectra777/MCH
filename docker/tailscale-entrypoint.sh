#!/bin/sh
set -eu

STATE_DIR="${TS_STATE_DIR:-/var/lib/tailscale}"
SOCKET="${TS_SOCKET:-/tmp/tailscaled.sock}"
HOSTNAME="${TS_HOSTNAME:-mch}"
EXTRA_ARGS="${TS_EXTRA_ARGS:---accept-routes --accept-dns=true}"

if [ -z "${TS_AUTHKEY:-}" ]; then
  echo "TS_AUTHKEY is required" >&2
  exit 1
fi

mkdir -p "${STATE_DIR}"

tailscaled --tun=userspace-networking --state="${STATE_DIR}/tailscaled.state" --socket="${SOCKET}" &
TAILSCALED_PID=$!

tries=0
until [ -S "${SOCKET}" ]; do
  tries=$((tries + 1))
  if [ "${tries}" -gt 30 ]; then
    echo "tailscaled socket did not appear at ${SOCKET}" >&2
    kill "${TAILSCALED_PID}" || true
    wait "${TAILSCALED_PID}" || true
    exit 1
  fi
  sleep 1
done

tailscale --socket="${SOCKET}" up --authkey="${TS_AUTHKEY}" --hostname="${HOSTNAME}" ${EXTRA_ARGS}

# Tailscale 1.90+ uses `serve --bg <target>` syntax.
if ! tailscale --socket="${SOCKET}" serve --bg http://127.0.0.1:3030; then
  # Backward compatibility with older CLI syntax.
  tailscale --socket="${SOCKET}" serve https / http://127.0.0.1:3030
fi

tailscale --socket="${SOCKET}" serve status || true

wait "${TAILSCALED_PID}"
