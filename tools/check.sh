#!/usr/bin/env bash
# Полная пред-коммитная проверка: fmt + тесты + clippy + все 4 цели сборки.
# Запуск: tools/check.sh   (тайм-аут ~1-2 мин на прогретом кэше)
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

echo "== fmt =="
cargo fmt --check
echo "== test =="
cargo test --release
echo "== clippy =="
cargo clippy --release --all-targets -- -D warnings
echo "== targets =="
for t in x86_64-unknown-linux-gnu x86_64-unknown-linux-musl \
         aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf; do
    cargo build --release --target "$t" | tail -1
done
echo "check: ok"
