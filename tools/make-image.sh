#!/usr/bin/env bash
# Собрать контейнерный образ zoporter для текущей (или заданной) архитектуры.
# Использование: tools/make-image.sh [x86_64-unknown-linux-musl|aarch64-unknown-linux-musl] [tag]
set -euo pipefail
cd "$(dirname "$0")/.."
TRIPLE="${1:-$(rustc -vV | awk '/^host/{print $2}')}"
VERSION=$(awk -F'"' '/^version/{print $2; exit}' Cargo.toml)
TAG="${2:-zoporter:${VERSION}}"
cargo build --release --target "$TRIPLE"
cp "target/$TRIPLE/release/zoporter" deploy/docker/zoporter
docker build -t "$TAG" deploy/docker/
rm -f deploy/docker/zoporter
echo "готов образ: $TAG (из $TRIPLE)"
echo "экспорт: docker save -o zoporter-image.tar $TAG"
