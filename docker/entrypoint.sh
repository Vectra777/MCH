#!/usr/bin/env bash
set -euo pipefail

: "${MCH_DATA_DIR:=/app/data}"
: "${MCH_WEB_DIST:=/app/web-dist}"
: "${MCH_BIND:=0.0.0.0:3030}"

mkdir -p "$MCH_DATA_DIR"

echo "[mch] init data dir: $MCH_DATA_DIR"
/app/mch --data-dir "$MCH_DATA_DIR" init

echo "[mch] starting daemon on $MCH_BIND"
exec /app/mch --data-dir "$MCH_DATA_DIR" run
