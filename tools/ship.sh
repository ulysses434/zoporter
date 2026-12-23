#!/usr/bin/env bash
# ship.sh — доставить zoporter на машину ОДНОЙ командой.
#   tools/ship.sh a@opi5-0                 # голый бинарь (установщик сам определит arch)
#   tools/ship.sh a@opi5-0 image [opi]     # контейнером (tar ~300 КБ + install-container.sh)
#   tools/ship.sh a@opi5-0 binary server   # роль в инвентарь парка
# Что делает: узнаёт arch по ssh, подбирает готовый файл из dist/, кладёт
# установщик, запускает его через sudo, проверяет /metrics с этой машины.
set -euo pipefail
cd "$(dirname "$0")/.."
HOST="${1:?usage: ship.sh user@host [binary|image] [role]}"
MODE="${2:-binary}"
ROLE="${3:-manual}"
VERSION=$(awk -F'"' '/^version/{print $2; exit}' Cargo.toml)

ARCH=$(ssh -o ConnectTimeout=8 "$HOST" 'uname -m')
case "$ARCH" in
  x86_64)  T=x86_64-linux-musl;    RT=x86_64-unknown-linux-musl ;;
  aarch64) T=aarch64-linux-musl;   RT=aarch64-unknown-linux-musl ;;
  armv7l|armv8l) T=armv7-linux-musleabihf; RT=armv7-unknown-linux-musleabihf ;;
  *) echo "неизвестная архитектура $ARCH — собери бинарь вручную (см. INSTALL.md)"; exit 1 ;;
esac
BIN="dist/zoporter-$T"

if [ "$MODE" = image ]; then
  TAG="zoporter:$VERSION-$T"
  docker image inspect "$TAG" >/dev/null 2>&1 || tools/make-image.sh "$RT" "$TAG"
  echo "→ сохраню образ $TAG и понесу на $HOST ($(ssh "$HOST" uname -m))"
  docker save "$TAG" | gzip > /tmp/zoporter-image.tar.gz
  scp -q deploy/install-container.sh "$HOST:zoporter-install.sh"
  gzip -dc /tmp/zoporter-image.tar.gz | ssh "$HOST" 'cat > zoporter-image.tar'
  rm -f /tmp/zoporter-image.tar.gz
  ssh -t "$HOST" "sudo sh zoporter-install.sh zoporter-image.tar $ROLE && rm -f zoporter-image.tar zoporter-install.sh"
else
  [ -f "$BIN" ] || { echo "нет $BIN — сначала: cargo build --release --target <triple>"; exit 1; }
  echo "→ несу $BIN ($(du -k "$BIN" | cut -f1) KiB) на $HOST ($ARCH)"
  scp -q "$BIN" "$HOST:zoporter.bin"
  scp -q deploy/install-local.sh "$HOST:zoporter-install.sh"
  ssh -t "$HOST" "sudo sh zoporter-install.sh zoporter.bin $ROLE && rm -f zoporter.bin zoporter-install.sh"
fi

echo "→ проверка с этой машины:"
sleep 2
H=$(echo "$HOST" | tr '@' ':')
H=${H#*:}
curl -sf -m 5 "http://$H:5500/healthz" >/dev/null && echo "   healthz ok"
curl -s -m 5 "http://$H:5500/metrics" | grep -m1 build_info
