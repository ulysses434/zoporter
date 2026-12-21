#!/usr/bin/env bash
# Раскатка zoporter на Linux-часть парка.
# boards.txt: строки вида  user@host:arch,  arch ∈ {aarch64, armv7, x86_64}
#   opi5-0.local:  aarch64  ->  a@opi5-0:aarch64
set -euo pipefail
cd "$(dirname "$0")/.."
LIST="${1:-boards.txt}"

while read -r entry; do
  [[ -z "$entry" || "$entry" == \#* ]] && continue
  host="${entry%%:*}"; arch="${entry##*:}"
  bin="dist/zoporter-${arch}-linux-musl"
  [[ -f "$bin" ]] || { echo "skip $host: нет $bin"; continue; }
  echo "=== $host ($arch)"
  scp -q "$bin" "$host:zoporter.new"
  scp -q deploy/zoporter.service "$host:zoporter.service"
  ssh "$host" '
    sudo install -m755 zoporter.new /usr/local/bin/zoporter &&
    rm zoporter.new &&
    sudo cp zoporter.service /etc/systemd/system/ &&
    sudo systemctl daemon-reload &&
    sudo systemctl enable --now zoporter &&
    /usr/local/bin/zoporter --once | grep -E "build_info|load_instant" | head -3
  '
done < "$LIST"
