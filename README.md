# zoporter

**Lightweight metrics exporter for a fleet of Linux machines: SBCs (Orange Pi H3…RK3588),
x86 servers, desktops.** Prometheus/VictoriaMetrics text format, pull model.
Zero dependencies, one static binary, ~0.7 MiB RSS, container metrics without docker socket.

Лёгкий экспортёр метрик для парка машин. Один статический бинарь на Rust **без единой
зависимости**: читает `/proc` и `/sys`, отдаёт `/metrics` в Prometheus-формате.
Делает то, за чем обычно тащат связку node_exporter + cAdvisor (~80 МБ RAM), —
за ~1 МБ и без единой привилегии.

**v0.6.0 — Linux** (x86_64 / aarch64 / armv7). Поддержка macOS — в планах отдельным бэкендом.

## Быстрый старт

```sh
# готовый статический бинарь — из Releases этого репозитория:
wget https://github.com/ulysses434/zoporter/releases/latest/download/zoporter-x86_64-linux-musl -O /usr/local/bin/zoporter
chmod +x /usr/local/bin/zoporter
zoporter --once            # один снимок метрик в stdout — диагностика без сервера
zoporter                   # :5500/metrics; дальше — vmagent/Prometheus + deploy/zoporter.service
```

Контейнером на хост-машину (метрики хоста из scratch-контейнера, non-root):
`tools/make-image.sh && docker run -d -v /:/host:ro,rslave -p 5500:5500 zoporter:local --path-rootfs /host`.
Kubernetes — `deploy/k8s/zoporter-daemonset.yaml` (DaemonSet, non-root, без capabilities).
Пошаговая установка — **[INSTALL.md](INSTALL.md)**.
Универсальный установщик для **Windows / Linux / macOS** с автоподбором свободного
порта — **[README-INSTALL.md](README-INSTALL.md)**: `.\deploy\install.ps1` (Windows),
`sudo pwsh ./deploy/install.ps1` (Linux/macOS).

## Измеренная себестоимость (домашний стенд, сутки под vmagent)

| | zoporter | node_exporter | cAdvisor |
|---|---|---|---|
| RSS за 18 ч | **0.7 MiB** (0 утечек, 2 нити) | ~21 MiB | ~60 MiB, `privileged` |
| payload на скрейп | **40 KB** / 427 серий | 107 KB | 218 KB |
| CPU ядра | 0.3–0.7 % | ~9 % | ~3 % |
| зависимости | **0 crates** | ~50 | ~80 |

Паритет против node_exporter/cAdvisor на скрейпе 1 с: 42 пары точные, 0 расхождений —
воспроизводимый харнесс сверки в `observability/` (`compare-exporters.py`, дашборды),
сравнение с netdata/telegraf/glances — **[observability/bench/BENCH.md](observability/bench/BENCH.md)**.

## Зачем, если есть node_exporter

- `node_load1/5/15` — это ядровое экспоненциальное сглаживание (τ≈60/300/900 с),
  обновляемое раз в 5 секунд. Скрейп хоть каждый метр — увидишь среднее за минуту.
  zoporter отдаёт **мгновенную нагрузку** (задачи R+D) и собственный EWMA с окнами 10/30/60 с.
- zoporter собирает метрики **внутренним тикером раз в 1 с** и отдаёт готовый снимок:
  скрейп не влияет на качество сэмплирования.
- Сырые счётчики (для честного `rate()`) + производные за тик (для плавного графика) — рядом.
- Метрики контейнеров (cpu/mem/rss/psi/io/throttled/oom, pod-агрегаты k8s) — напрямую из
  cgroup v2: без docker socket, без kubelet API, без привилегий. На SBC это замена cAdvisor.
- Температуры с порогами crit/max, host PSI, TCP-деградация (ретраны, переполнение
  accept-очереди), inode'ы — алерты, которых у базового набора exporters нет.
- Статический бинарь <600 КБ, RSS 0.7 MiB, 0 зависимостей, CPU ~0.3%.

## Безопасность

Экспортёр не умеет TLS и аутентификации — это осознанный non-goal. Метрики содержат
инвентарь машины (board, IP, пути монтирований, имена контейнеров): держите :5500
в сегменте мониторинга или за reverse-proxy/CIDR-фильтром.

## Как устроен

Один поток-тикер (`sleep_until` по `Instant`): раз в секунду читает `/proc`+`/sys`,
считает дельты/производные и собирает **готовый текст `/metrics` в `Arc<String>`**.
HTTP-поток только отдаёт строку — скрейп не влияет на точность сэмплирования
(0.3 мс на выдачу, 0 аллокаций в пути). Модули: cpu/load/thermal/freq/mem/disk/net/fs/statvfs/info.
Контейнерный режим (v0.3.0): `--path-rootfs /host` — все пути через префикс;
`/proc/net` и mounts читаются от pid 1 (иначе увиделся бы netns/mountns контейнера),
hostname — из `/host/etc/hostname`. На хосте живёт либо юнитом, либо контейнером
`scratch` ~1 МБ, gzip-tar для переноса ~300 КБ (см. INSTALL.md).

## Метрики (префикс `zoporter_`)

| Метрика | Тип | Метки | Источник |
|---|---|---|---|
| `cpu_seconds_total` | counter | cpu, mode | /proc/stat (jiffies) |
| `cpu_usage_pct`, `cpu_iowait_pct`, `cpu_steal_pct` | gauge | cpu | дельта за тик |
| `cpu_sched_busy_seconds_total` ⚠ | counter | cpu | /proc/schedstat, наносекунды (поле cpu_busy подтверждено; cpu_idlet — семантика под вопросом, только сырой счётчик) |
| `load_seconds` | gauge | window, kind=kernel/ewma | /proc/loadavg + наш EWMA(10s/30s/60s) |
| `load_instant_tasks` | gauge | — | procs_running+procs_blocked |
| `temperature_celsius`, `temperature_crit_celsius`, `temperature_max_celsius` | gauge | chip, input, label | /sys/class/hwmon + thermal_zone (всегда); пороги crit/max/trip — для алертов; sentinel-мусор (65535000) фильтруется |
| `fan_rpm`, `fan_pwm_duty` | gauge | chip, input | hwmon |
| `cpu_scaling_frequency_{,min_,max_}hertz`, `cpu_frequency_{min,max}_hertz`, `cpu_frequency_performance_governed` | gauge | policy | cpufreq DVFS (по конвенции node_exporter) |
| `cpu_throttle_events_total` | counter | level | thermal_throttle (x86): реальные троттлинг-события |
| `memory_bytes` | gauge | kind | /proc/meminfo (12 полей) |
| `vmstat_total` | counter | field | pswp*, pgscan_direct, compact_stall, oom_kill — замена PSI |
| `disk_{reads,writes}_total`, `disk_{read,write}_bytes_total`, `disk_io_time_seconds_total` | counter | device | /proc/diskstats (только базовые устройства: sd*/vd*/nvmeNnM/mmcblkN/xvd*) |
| `disk_inflight` | gauge | device | |
| `disk_ops_per_sec`, `disk_bytes_per_sec` | gauge | device, direction | дельты за тик |
| `disk_io_util_pct`, `disk_await_ms`, `disk_queue_avg` | gauge | device | дельты за тик |
| `net_{bytes,packets,errs,drops}_total` | counter | device, direction | /proc/net/dev (кроме lo/veth*/docker*/br-*/tunl*/tap*/kube*/flannel*/cni*) |
| `net_bytes_per_sec` | gauge | device, direction | дельты за тик |
| `filesystem_{size,used,free}_bytes`, `filesystem_used_ratio`, `filesystem_files_{total,free}`, `filesystem_collector_enabled` | gauge | mountpoint, fstype, device | statvfs по реальным ФС (псевдо/bind отсечены); inode'ы с v0.6.0; enabled=0 на 32-бит (layout statvfs не проверен) |
| `container_cpu_seconds_total`, `container_memory_usage_bytes`, `container_memory_rss_bytes`, `container_processes`, `container_psi_some_avg10`, `container_io_bytes_total`, `container_cpu_throttled_{seconds,periods}_total`, `container_oom_events_total`, `container_collector_enabled` | counter/gauge | kind(docker/containerd/crio/pod), id, qos, pod_uid, pod, namespace | cgroup v2 напрямую (v0.4.0): без docker socket и kubelet API; pod_uid/qos из имён kubepods-срезов. usage=memory.current, rss=anon (как у cAdvisor); throttled/oom — только при ненулевых (нет серии = 0); enabled{mode=v2/v1/none} — почему метрик может не быть |
| `build_info` | gauge | version, os, arch, board, ip, host_role | device-tree → DMI + флаги `--ip`/`--role` |
| `uptime_seconds`, `boot_time_seconds` | gauge | — | /proc/uptime; btime из /proc/stat — epoch загрузки без NTP-скевов |
| `psi_{some,full}_avg{10,60,300}`, `psi_{some,full}_total_seconds` | gauge/counter | resource(cpu/memory/io), kind | /proc/pressure (ядро ≥4.20) с v0.6.0: реальные stall-доли; vmstat-слой — fallback старых ядер |
| `net_tcp_*` (retrans_segs, established, listen_overflows, timeouts, …), `net_udp_*` (rcvbuf_errors, …) | counter/gauge | — | /proc/net/snmp + /proc/net/netstat с v0.6.0: деградация сети до жалоб |
| `sample_interval_seconds`, `collect_duration_seconds`, `ticks_total`, `collect_failures_total` | gauge/counter | — | самодиагностика: interval — честный период между тиками (с v0.5.0 без duration), видно залипания (SD-карта, стоп-мир) |

## Сборка

```sh
cargo build --release                                     # хост
cargo build --release --target x86_64-unknown-linux-musl  # x86-серверы, статик
# для ARM нужен zig-cc как линкер (см. .cargo/config.toml):
cargo build --release --target aarch64-unknown-linux-musl       # OPI 5/Zero 2W/3, ARM-серверы
cargo build --release --target armv7-unknown-linux-musleabihf   # OPI PC Plus и прочий 32-bit
```

Парсеры, фильтры устройств, парсинг cgroup-имён и форматирование покрыты
юнит-тестами (22 теста, без сети и железа). Полная пред-коммитная проверка —
`tools/check.sh` (fmt + тесты + clippy + все 4 цели).

## Запуск

```sh
zoporter --help
zoporter --once                      # один снимок в stdout — диагностика платы без vmagent
zoporter --listen 0.0.0.0:5500 --interval-secs 1 --role opi --ip 192.168.1.42
```

- `--listen` — адрес `/metrics` (по умолчанию `0.0.0.0:5500`)
- `--interval-secs` — период сбора, 1..60 (по умолчанию 1)
- `--instance` — метка instance (по умолчанию hostname)
- `--ip` — IP хоста в инвентаре (`build_info{ip=...}`); `--role` — назначение (opi/server/mac)
- `--label k=v` — дополнительная метка на все серии (повторяемо). Ключ проверяется:
  `[a-zA-Z_][a-zA-Z0-9_]*`, без `__`-префикса, без дубликатов и не из зарезервированных
  (`instance`, `device`, `kind`, …) — иначе zoporter не стартует (exit 2).
- `--path-rootfs /host` — корень ФС хоста для `/proc` и `/sys`: режим контейнера
  (как `--path.rootfs` у node_exporter). Без флага — обычный режим на хосте.
  Нюансы реализованы честно: mounts/net/dev читаются от pid 1, hostname — из `/host/etc/hostname`.
- `--once` — два тика с паузой 300 мс и печать в stdout

`GET /metrics` — метрики, `GET /healthz` — ok, `GET /` — заглушка.

## Развёртывание (Linux) — контейнер, не демон

Кратко и по шагам — **[INSTALL.md](INSTALL.md)**.

```sh
# образ (статик-musl на scratch: бинарь <600 КБ, образ ~1 МБ, gzip-tar ~300 КБ):
tools/make-image.sh aarch64-unknown-linux-musl zoporter:0.6.0

# или вообще одной командой (arch по ssh, доставка, установка, проверка):
tools/ship.sh a@opi5-0            # бинарь; контейнером: tools/ship.sh a@opi5-0 image opi

# вручную по шагам (то же, что делает ship.sh):
docker save -o zoporter.tar zoporter:0.6.0 && scp zoporter.tar opi5-0:
ssh opi5-0 'sudo sh install-container.sh zoporter.tar opi'
```

`deploy/install-container.sh` сам определит docker/podman, загрузит образ, сгенерит
systemd-юнит (`--network=host`, bind корня `/host:ro`) и включит сервис.
Голый бинарь тоже работает (демон через `deploy/install-local.sh`) — запасной путь
для машин без контейнерного рантайма; `--path-rootfs` там не нужен.

## vmagent

## Kubernetes

`deploy/k8s/zoporter-daemonset.yaml` — DaemonSet по одному поду на ноду:
`hostNetwork` + `hostPort 5500`, bind корня `/host:ro` + тот же
`--path-rootfs /host`, лимиты 100m/64Mi, толерации ко всем узлам, headless
Service для `kubernetes_sd role: endpoints`. В k8s-режиме дополнительно
работает cgroup-коллектор (v0.4.0): видно CPU/RAM/PSI/IO каждого контейнера
рантайма и агрегаты подов с `pod_uid`/`qos`/`namespace` — без docker socket,
kubelet API и вообще прав. Скрейп — аннотациями `prometheus.io/*` (уже в манифесте)
или endpoints; `kube-state-metrics` остаётся источником имён/статусов подов,
zoporter — источник чисел с ноды.

```yaml
# deploy/scrape-zoporter.yaml → подключить через -promscrape.config
scrape_configs:
  - job_name: zoporter
    scrape_interval: 1s
    scrape_timeout: 900ms
    static_configs:
      - targets: ['opi5-0:5500', 'opi-h3-1:5500', 'srv-x86:5500']
```

Хранение: ~150–350 серий/машина; при 1s-скрейпе VM сжимает это без проблем,
но при большом парке можно `scrape_interval: 3s` — внутренние метрики-дельты
ot этого не тупеют (тик экспортёра остаётся 1с, `rate()` по счётчикам тоже).

## Планка v1.1

- macOS-бэкенд: mach host_processor_info / HOST_SCHED_INFO / VM statistics,
  getifaddrs — рукописно; диск — sysinfo; температуры — SMC (creйт `smc`,
  карты ключей Intel/Apple Silicon, авто-детект по hw.model)
- push-режим в VictoriaMetrics `POST /api/v1/import/prometheus` (plaintext, без protobuf)
- PSI-коллектор (если CONFIG_PSI=y)
- IPMI (серверные корпуса), SMART
- TOML-конфиг вместо одних флагов

## Дашборды (Grafana)

В `observability/grafana/provisioning/dashboards/zoporter/` — два provisioned-дашборда:

| UID | Что |
|---|---|
| `zoporter-hosts` | парк одной таблицей: Хост (клик → детали), IP, плата, роль, CPU%, RAM%, LA, диск /%, темп., «молчит, с» — с фоновой подсветкой порогов |
| `zoporter` | детальный разбор хоста: точный CPU/load, частоты, ФС, диск, сеть, контейнеры, самодиагностика |
