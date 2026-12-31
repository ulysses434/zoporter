#!/bin/sh
# Универсальная обёртка: ставит zoporter на Linux/macOS (и на Windows через pwsh 7).
#   sudo ./install.sh [путь-к-бинарю] [роль]
#   sudo ./install.sh --port 9285 --binary ./zoporter --role server
# Всю работу делает install.ps1 (PowerShell 7 — pwsh). На Windows запускайте
# install.cmd или: powershell -ExecutionPolicy Bypass -File install.ps1
set -e
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
PS="$DIR/install.ps1"

if ! command -v pwsh >/dev/null 2>&1; then
    echo "[zoporter] PowerShell 7 (pwsh) не найден." >&2
    echo "[zoporter] Установите: https://learn.microsoft.com/powershell/scripting/install/installing-powershell" >&2
    echo "[zoporter] Или скачайте бинарь из Releases и запустите вручную:" >&2
    echo "[zoporter]   ./zoporter --listen 0.0.0.0:5500" >&2
    exit 1
fi

# Позиционные аргументы: install.sh [бинар] [роль] — остальное уходит в install.ps1
ARGS=""
if [ $# -ge 1 ] && [ "${1#-}" = "$1" ]; then
    ARGS="$ARGS -Binary \"$1\""
    shift
fi
if [ $# -ge 1 ] && [ "${1#-}" = "$1" ]; then
    ARGS="$ARGS -Role \"$1\""
    shift
fi
for a in "$@"; do
    ARGS="$ARGS \"$a\""
done

exec pwsh -NoProfile -File "$PS" $ARGS
