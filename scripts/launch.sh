#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DATA_DIR="$ROOT_DIR/data"
WEB_DIST="$ROOT_DIR/crates/mch-web/dist"
BIND_ADDR="127.0.0.1:3030"
PROFILE=""
SKIP_WEB_BUILD="false"
SKIP_INIT="false"

usage() {
  cat <<'USAGE'
Usage: scripts/launch.sh [options]

Launches mch end-to-end:
1) optional init
2) optional trunk web build
3) runs daemon

Options:
  --data-dir <path>      Data directory (default: ./data)
  --web-dist <path>      Built web assets directory (default: ./crates/mch-web/dist)
  --bind <addr:port>     Daemon bind address (default: 127.0.0.1:3030)
  --release              Use release profile for cargo commands
  --skip-web-build       Skip `trunk build --release`
  --skip-init            Skip `mch init`
  -h, --help             Show this help
USAGE
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --data-dir)
      DATA_DIR="$2"
      shift 2
      ;;
    --web-dist)
      WEB_DIST="$2"
      shift 2
      ;;
    --bind)
      BIND_ADDR="$2"
      shift 2
      ;;
    --release)
      PROFILE="--release"
      shift
      ;;
    --skip-web-build)
      SKIP_WEB_BUILD="true"
      shift
      ;;
    --skip-init)
      SKIP_INIT="true"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      usage
      exit 1
      ;;
  esac
done

cd "$ROOT_DIR"

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: cargo not found in PATH." >&2
  exit 1
fi

if [[ "$SKIP_INIT" != "true" ]]; then
  echo "==> Initializing mch data dir at: $DATA_DIR"
  cargo run $PROFILE -p mch -- --data-dir "$DATA_DIR" init
fi

if [[ "$SKIP_WEB_BUILD" != "true" ]]; then
  if ! command -v trunk >/dev/null 2>&1; then
    echo "Error: trunk not found in PATH." >&2
    echo "Install with: cargo install trunk" >&2
    exit 1
  fi

  echo "==> Building web dashboard with trunk"
  (
    cd "$ROOT_DIR/crates/mch-web"
    NO_COLOR=true trunk build --release
  )
fi

echo "==> Launching mch daemon"
echo "    MCH_DATA_DIR=$DATA_DIR"
echo "    MCH_WEB_DIST=$WEB_DIST"
echo "    MCH_BIND=$BIND_ADDR"
echo "    URL: http://$BIND_ADDR"

MCH_DATA_DIR="$DATA_DIR" \
MCH_WEB_DIST="$WEB_DIST" \
MCH_BIND="$BIND_ADDR" \
cargo run $PROFILE -p mch -- run
