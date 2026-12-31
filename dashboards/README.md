# zoporter — готовые дашборды Grafana

JSON-дашборды для метрик `zoporter_*`. Все запросы проверены на VictoriaMetrics
стенда (`observability/TEST-STAND.md`). Источник данных — Prometheus-совместимый
датасорс с UID `prometheus` (в тестовом стенде это VictoriaMetrics).

| Файл | UID | Назначение | Панелей |
|---|---|---|---|
| `zoporter-main.json` | `zp-main` | **главный** — всё на одном экране: сводка, хосты, CPU, load, память, диски, сеть, PSI, контейнеры, самодиагностика, точность | 21 |
| `zoporter-overview.json` | `zp-overview` | обзор парка: таблица хостов, сводные CPU/RAM/диск/температура | 10 |
| `zoporter-detail.json` | `zp-detail` | детальный хост (переменная `$instance`) | 14 |
| `zoporter-containers.json` | `zp-containers` | контейнеры из cgroup v2 (zoporter_container_*) | 10 |
| `zoporter-network.json` | `zp-network` | сеть, TCP/UDP-счётчики | 6 |

## Переменная `$instance`

Во всех дашбордах есть переменная `instance`:

```
label_values(zoporter_build_info, instance)
```

Значение берётся из метки `instance` — это имя хоста из самого экспортёра
(при скрейпе через vmagent `exported_instance` переименовывается в `instance`).
`All`/`multi` поддерживаются.

## Импорт

```powershell
# Grafana API
$json = Get-Content dashboards/zoporter-overview.json -Raw
$body = '{"dashboard":' + $json + ',"overwrite":true}'
Invoke-RestMethod -Uri http://127.0.0.1:8081/api/dashboards/db -Method Post `
  -Body $body -ContentType 'application/json'
```

Или: Grafana → Dashboards → New → Import → загрузить JSON.

## Метрики, которые используются

- **CPU**: `zoporter_cpu_usage_pct`, `zoporter_cpu_iowait_pct`, `zoporter_cpu_steal_pct`,
  `zoporter_cpu_seconds_total`, `zoporter_cpu_sched_busy_seconds_total`
- **Load**: `zoporter_load_seconds` (kind=kernel/ewma), `zoporter_load_instant_tasks`
- **Память**: `zoporter_memory_bytes{kind=...}`, `zoporter_vmstat_total`
- **Диск**: `zoporter_disk_bytes_per_sec`, `zoporter_disk_ops_per_sec`,
  `zoporter_disk_io_util_pct`, `zoporter_disk_await_ms`, `zoporter_disk_*_total`
- **ФС**: `zoporter_filesystem_used_ratio`, `zoporter_filesystem_size_bytes`,
  `zoporter_filesystem_files_free`
- **Сеть**: `zoporter_net_bytes_per_sec`, `zoporter_net_errs_total`,
  `zoporter_net_drops_total`, `zoporter_net_tcp_*`, `zoporter_net_udp_*`
- **PSI**: `zoporter_psi_{some,full}_avg{10,60,300}`, `zoporter_psi_*_total_seconds`
- **Температуры**: `zoporter_temperature_celsius`, `zoporter_temperature_crit_celsius`
- **Контейнеры**: `zoporter_container_cpu_seconds_total`,
  `zoporter_container_memory_usage_bytes`, `zoporter_container_io_bytes_total`,
  `zoporter_container_psi_some_avg10`, `zoporter_container_oom_events_total`,
  `zoporter_container_cpu_throttled_periods_total`
- **Самодиагностика**: `zoporter_sample_interval_seconds`,
  `zoporter_collect_duration_seconds`, `zoporter_ticks_total`,
  `zoporter_collect_failures_total`, `zoporter_build_info`

## Примечания

- Панели с `rate(...[1m])` требуют интервала скрейпа ≤ 1m; в стенде
  vmagent скрейпит zoporter раз в 1 секунду.
- Если ваш датасорс имеет другой UID, замените `"uid": "prometheus"` в
  `datasource`-полях на свой (или создайте датасорс с UID `prometheus`).
- Дашборды не привязаны к стенду: работают с любым Prometheus-совместимым
  хранилищем, где есть метрики zoporter.
