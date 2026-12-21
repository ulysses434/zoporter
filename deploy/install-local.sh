#!/bin/sh
# Установка zoporter на текущую машину одной командой (запускать ОТ ROOT или через sudo):
#   sudo sh install-local.sh ./zoporter-aarch64-linux-musl
set -e
BIN="${1:-zoporter}"
[ "$(id -u)" = 0 ] || { echo "запусти через sudo: sudo sh $0 $BIN"; exit 1; }
[ -f "$BIN" ] || { echo "нет файла бинаря: $BIN (сначала scp нужный zoporter-<arch>-linux-musl сюда)"; exit 1; }
install -m 0755 "$BIN" /usr/local/bin/zoporter
cat > /etc/systemd/system/zoporter.service <<'UNIT'
[Unit]
Description=zoporter — lightweight metrics exporter
After=network.target

[Service]
ExecStart=/usr/local/bin/zoporter --listen 0.0.0.0:5500 --interval-secs 1
Restart=always
RestartSec=2
Nice=10
IOSchedulingClass=best-effort
IOSchedulingPriority=7
MemoryMax=64M
CPUWeight=10
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
NoNewPrivileges=yes

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable --now zoporter
sleep 1
echo "--- статус: $(systemctl is-active zoporter) ---"
/usr/local/bin/zoporter --once 2>/dev/null | grep -E 'build_info|load_instant' || true
echo "готово: http://$(hostname -f 2>/dev/null || hostname):5500/metrics"
