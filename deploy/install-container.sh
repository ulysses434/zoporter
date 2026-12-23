#!/bin/sh
# Установка zoporter в контейнере (docker или podman) одной командой:
#   sudo sh install-container.sh zoporter-0.5.0-aarch64.tar [роль]   # образ из tar
#   sudo sh install-container.sh ghcr.io/you/zoporter:0.5.0 [роль]    # образ из registry
# Роль: opi, server, mac... (по умолчанию manual). Сеть host, /host — ридонли bind корня.
set -e
SRC="${1:?нужен tar с образом или image:tag}"
ROLE="${2:-manual}"
[ "$(id -u)" = 0 ] || { echo "запусти через sudo: sudo sh $0 $SRC $ROLE"; exit 1; }

if command -v docker >/dev/null; then ENGINE=docker
elif command -v podman >/dev/null; then ENGINE=podman
else echo "нет ни docker, ни podman — используй install-local.sh (голый бинарь)"; exit 1; fi

if [ -f "$SRC" ]; then
  IMG=$($ENGINE load -i "$SRC" | grep -oE '[^ ]+:[^ ]+$' | tail -1)
  [ -n "$IMG" ] || { echo "не удалось прочитать имя образа из $SRC"; exit 1; }
else
  IMG="$SRC"
  $ENGINE pull "$IMG"
fi

IP=$(hostname -I 2>/dev/null | awk '{print $1}')
[ -n "$IP" ] || IP=127.0.0.1
NETFLAG="--network=host"; [ "$ENGINE" = podman ] && NETFLAG="--net=host"

cat > /etc/systemd/system/zoporter.service <<UNIT
[Unit]
Description=zoporter exporter (container)
After=network-online.target $ENGINE.service
Wants=network-online.target

[Service]
Restart=always
RestartSec=5
ExecStartPre=-$ENGINE rm -f zoporter
ExecStart=$ENGINE run --rm --name zoporter $NETFLAG \\
    --mount type=bind,src=/,dst=/host,options=rbind:ro \\
    --restart=no --label io.zoporter=1 \\
    $IMG --path-rootfs /host --ip $IP --role $ROLE
ExecStop=$ENGINE stop zoporter

[Install]
WantedBy=multi-user.target
UNIT

systemctl daemon-reload
systemctl enable --now zoporter
sleep 2
echo "--- статус: $(systemctl is-active zoporter) | образ=$IMG ip=$IP role=$ROLE ---"
curl -s http://127.0.0.1:5500/metrics | grep -E 'build_info|load_instant' || true
echo "готово: http://$(hostname -f 2>/dev/null | hostname):5500/metrics"
