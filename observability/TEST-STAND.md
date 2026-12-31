# Тестовый стенд: VictoriaMetrics + vmagent + zoporter + Grafana

Мониторинг хоста (Windows + Docker Desktop) в контейнерах:

```
zoporter :5500  ──┐
                  ├─► vmagent :8429 ──► VictoriaMetrics :8428 ──► Grafana :8081
cadvisor :8080 ───┘       (скрейп 1s)        (хранение 30d)        (дашборды)
```

| Сервис | Контейнер | Порт | Что делает |
|---|---|---|---|
| zoporter | `zt-zoporter` | 5500 | экспортёр метрик хоста (`--path-rootfs /host`) |
| vmagent | `zt-vmagent` | 8429 | скрейпит zoporter (1s) и cadvisor (5s), пишет в VM |
| VictoriaMetrics | `zt-victoria` | 8428 | хранилище (30 дней) |
| Grafana | `zt-grafana` | 8081 | дашборды (admin/admin, анонимный доступ тоже включён) |
| cAdvisor | `zt-cadvisor` | 8088 | метрики контейнеров (для сравнения) |

## Запуск

```powershell
# 1. образ zoporter (статический musl-бинарь, см. tools/make-image.sh; без Rust можно собрать в контейнере rust:1-slim)
docker build -t zoporter:local deploy/docker

# 2. весь стенд
docker compose -f observability/docker-compose.yml up -d

# 3. проверить
curl http://127.0.0.1:5500/healthz
curl http://127.0.0.1:8428/api/v1/query?query=count({job="zoporter"})
```

Открыть в браузере:

- Grafana: <http://127.0.0.1:8081> (admin / admin или анонимно)
- VictoriaMetrics: <http://127.0.0.1:8428/vmui>
- vmagent targets: <http://127.0.0.1:8429/targets>

Остановить: `docker compose -f observability/docker-compose.yml down`
(с данными — `... down -v`).

## Что скрейпится

`observability/scrape.yml`:

- `zoporter` — `zoporter:5500`, интервал 1s. Метка `instance` берётся из
  `exported_instance` (имя хоста из самого экспортёра), а не из адреса контейнера.
- `cadvisor` — `cadvisor:8080`, интервал 5s.

## Дашборды

Готовые JSON-дашборды лежат в [`dashboards/`](../dashboards/):

| Файл | UID | Что показывает |
|---|---|---|
| [zoporter-overview.json](../dashboards/zoporter-overview.json) | `zp-overview` | обзор парка: таблица хостов + сводные CPU/RAM/диск/температура |
| [zoporter-detail.json](../dashboards/zoporter-detail.json) | `zp-detail` | детальный хост: CPU по ядрам, load, память, диски, сеть, PSI, самодиагностика |
| [zoporter-containers.json](../dashboards/zoporter-containers.json) | `zp-containers` | контейнеры из cgroup v2: CPU, память, IO, PSI, OOM, throttling |
| [zoporter-network.json](../dashboards/zoporter-network.json) | `zp-network` | сеть и TCP/UDP: трафик, ошибки, ретраны, переполнения |

Плюс штатные `observability/grafana/provisioning/dashboards/zoporter/`
(`zoporter`, `zoporter-hosts`, `zoporter-parity`) подключаются provisioning-ом.

### Импорт дашборда

Через API:

```powershell
$json = Get-Content dashboards/zoporter-overview.json -Raw
$body = '{"dashboard":' + $json + ',"overwrite":true}'
Invoke-RestMethod -Uri http://127.0.0.1:8081/api/dashboards/db -Method Post `
  -Body $body -ContentType 'application/json'
```

Или вручную: Grafana → Dashboards → New → Import → загрузить JSON.

## Особенности

- **Windows-хост**: монтирование `- /:/host:ro` работает, а `rslave`/`rshared`
  Docker Desktop не поддерживает — в compose используется просто `:ro`.
- `zoporter` собирается как статический musl-бинарь: gnu-сборка на `scratch`
  не запускается (нужны `libc`/`libgcc`). Для `tools/make-image.sh` нужен
  rustc и таргет `x86_64-unknown-linux-musl`.
- `node-exporter` из стенда убран: он требует `network_mode: host` и
  `pid: host` с host-монтированием, что в Docker Desktop на Windows даёт
  ошибку монтирования. Паритет-дашборд `zoporter-parity` будет частично
  пуст — это нормально.
- `cadvisor` требует `privileged` и `/dev/kmsg`; в Docker Desktop работает.

## Точность метрик: что и как проверялось

Проверено сравнением с Windows-счётчиками (Get-Counter, WMI, docker stats,
cAdvisor) на этой машине (Windows 11, 24 ядра, 32 GiB RAM, Docker Desktop).

### Главное: контейнер видит WSL2-машину, а не Windows

zoporter в контейнере читает --path-rootfs /host, но «хостом» для
Docker Desktop является **виртуальная машина WSL2** (Docker Desktop), а не
Windows. Это не баг zoporter: то же самое показывают docker info и
любой другой контейнер.

| Метрика | Windows | zoporter (WSL2) | Вывод |
|---|---|---|---|
| RAM total | 31.86 GiB | 15.54 GiB | WSL2-лимит, не физическая память Windows |
| RAM available | 14.38 GiB | 12.96 GiB | из MemAvailable WSL2 |
| CPU usage (среднее) | 7.3 % | 0.53 % | WSL2 считает только свою VM, Windows — всю систему |
| Диск C: | 83.4 % | 83.5 % | **совпадает** (через 9p-монтирование /mnt/host/c) |
| Кол-во ядер | 24 | 24 | совпадает |
| Контейнеры (память) | docker stats | cgroup v2 | **совпадает** (±1 MiB) |

Почему CPU расходится: в WSL2 /proc/stat считает время, отданное
WSL2-VM, а Windows-счётчик — всё процессорное время системы. WSL2-VM
использует ~0.5 %, остальное — процессы Windows. Это разные величины,
а не ошибка счётчика.

### Что совпадает точно

- **CPU по сырым счётчикам vs derived**: zoporter_cpu_usage_pct пересчитан
  из /proc/stat по дельте за тик; сравнение с ручным расчётом по
  zoporter_cpu_seconds_total даёт средние 0.539 % vs 0.531 % (n=20,
  макс. расхождение 0.13 п.п.) — т.е. формула точна.
- **Сумма CPU-секунд**: zoporter = 46048 с, /proc/stat = 46069 с.
- **Память total**: байт-в-байт равна MemTotal WSL2 (16688787456).
- **Диск C:**: 83.5 % (zoporter) vs 83.4 % (Windows).
- **Контейнеры**: zoporter_container_memory_usage_bytes совпадает с
  cAdvisor и docker stats (±1 MiB), cgroup v2 (mode="v2").
- **Самодиагностика**: sample_interval_seconds ≈ 0.9999, collect_duration_seconds
  ≈ 0.004 с, collect_failures_total = 0, 	icks_total растёт ~1/с.

### Как получить точные цифры для Windows

1. **На железе** (не в Docker Desktop) — поставить бинарь на Linux-хост,
   там /proc и /sys — настоящие, метрики точны.
2. **На Windows без WSL2-контейнера** — собрать нативный zoporter.exe
   и запустить как сервис: он читает /proc-эквивалент Windows-API
   (в текущей версии Windows-бэкенда нет — zoporter читает Linux-пути `/proc`/`/sys`, поддержка Windows/macOS — в планах).
3. **Из контейнера на Windows** — понимать, что метрики RAM/CPU относятся
   к WSL2-VM; диск C: через 9p и контейнерные метрики — точные.

### Дашборд «Точность»

В главном дашборде (dashboards/zoporter-main.json, UID zp-main) есть
панель 21: zoporter_cpu_usage_pct (derived) vs пересчёт из сырых
zoporter_cpu_seconds_total — при нормальной работе линии совпадают.

