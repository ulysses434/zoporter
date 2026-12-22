# Бенч: zoporter против опенсорс-агентов мониторинга

Замер на одном хосте (Ryzen BL51A7H, 12 ядер), все агенты — контейнеры,
арбитр — cAdvisor (одна и та же методика для всех). Окно 6 мин, 22.12.2026.
Воспроизведение: `docker compose -f observability/bench/docker-compose.yml up -d`,
затем `python3 observability/bench/measure.py 6m`.

## Себестоимость (меньше — лучше)

| агент | CPU, % ядра | RSS, MiB | WorkSet, MiB | модель |
|---|---:|---:|---:|---|
| beszel-agent | 0.07* | 3.5 | 4.5 | pull по запросу хаба (каждые 10с) |
| telegraf 1.x | 0.19 | 41.2 | 52.7 | пайплайн, интервал 10с |
| **zoporter 0.3.0** | **0.47** | **0.1** | **1.1** | pull, тик 1с + скрейп 1с |
| cAdvisor v0.55 | 1.24 | 19.9 | 79.3 | контейнеры, housekeeping 5с |
| glances 5.0 (web) | 2.14 | 58.2 | 60.5 | pull JSON REST, refresh ~2с |
| netdata (стац.) | 8.13 | 151.8 | 185.2 | свой БД 1с + UI + ML |
| node_exporter 1.8.2 | 11.87 | 9.5 | 17.1 | pull, скрейп 1с, 324 метрики |

\* beszel v0.21 перешёл на push-токены, живой хаб-контур в bench не
подключили (PocketBase 6 API); агент в простое — это нижняя оценка, при
опросе каждые 10с CPU ≈ 0.1–0.3 %. Хаб (ещё +11 MiB) — сервер, не агент.

Ключевое: zoporter — единственный, кто уложился в **1 MiB working set при
разрешении 1 с**. node_exporter при том же разрешении стоит в ~25 раз дороже
по CPU и в ~15 по памяти; telegraf дешевле всех по CPU, но ценой интервала
10 с и 40 MiB; glances/netdata несут UI/БД/движок прямо на машине.

## Покрытие сигналов (проверено живыми эндпоинтами)

| сигнал | zoporter | node_exporter | netdata | telegraf¹ | glances 5 | beszel |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| CPU %, per-core | ✅ тик 1с | ✅ | ✅ 1с | ✅ 10с | ✅ ~2с | ✅ 10с |
| load avg / instant R+D | ✅ +EWMA 10/30/60с | ✅ только avg | ✅ | ✅ | ✅ | la только |
| память + swap + детализация | ✅ 12 полей | ✅ всё meminfo | ✅ | ✅ | ✅ | только used% |
| диск usage (fs) | ✅ statvfs | ✅ | ✅ | ✅ | ✅ | ✅ % |
| diskio bytes/ops | ✅ | ✅ | ✅ | ✅ | ✅ (bytes/ops) | — |
| await / util / inflight | ✅ (await, %util, queue) | ✅ (из сырых) | ✅ chart disk_await | ✅ io_time | — | — |
| сеть per-device + blacklist | ✅ | ✅ | ✅ | ✅ | ✅ | суммарно |
| температуры hwmon/thermal | ✅ | ✅ | ✅ sensors | ✅ inputs.temp | ✅ sensors | — |
| вентиляторы rpm/pwm | ✅ +pwm | ✅ rpm | ✅ | — | — | — |
| cpufreq (в т.ч. measured) | ✅ +perf governor | ✅ scaling | ✅ | ✅ (cpu_freq, не вкл.) | — | — |
| thermal_throttle, schedstat | ✅ уникально | ✅ schedstat | — | — | — | — |
| счётчики процессов/списка | — (plan) | ✅ | ✅ +services | ✅ | ✅ | — |
| контейнеры | — (plan) | — | ✅ | ✅ (docker) | ✅ | ✅ |
| uptime/build_info/плата | ✅ board/ip/role | boot_time | ✅ | ✅ | ✅ | u только |

¹ конфигурация = минимальный эквивалент покрытия zoporter (cpu,mem,swap,system,
kernel,disk,diskio,net,temp,kernel_vmstat).

## Точность записи

Единый хранитель (VictoriaMetrics, скрейп 1 с) плюс прямые сличения
(`observability/tools/compare-exporters.py`, 40+ пар):

* сырые счётчики zoporter и node_exporter совпадают **побайтно**
  (schedstat busy: Δ 0.03 с из 7337 с; net: 892 Б из 428 МБ — только фаза
  чтения; память/ФС/LA: Δ = 0);
* все видимые расхождения — методика окна (gauge за тик 1 с против rate 1
  мин), не данные: при одинаковом методе Δ CPU = 0.02 п.п.;
* квантование zoporter: cpu % округлён до 1% (намеренно, дельты за тик),
  jiffies 0.01 с, частоты kHz, температуры — как отдаёт датчик;
* разрешение по времени: zoporter 1 с (тик+скрейп), node 1 с, netdata 1 с
  (внутренний БД), glances ~2 с, telegraf 10 с (дефолт), beszel 10 с.
  Короткие импульсы (2–3 с) гарантированно видят только 1-секундные.

## Ниша

* нужен полный хостовый телеметрия-комбайн с UI и алертами на борту → netdata;
* конвейер «собери и пришли куда угодно» → telegraf/Alloy;
* эталон Prometheus-экосистемы, все collect'оры → node_exporter (дорог на SBC);
* минимум глаз за минималками с своим UI → beszel (но нет температур/частот);
* **лёгкий pull-экспортёр с полным набором железа (темпы, частоты, троттлинг,
  schedstat, точность byte-exact) для зоопарка SBC/серверов под VM+Grafana —
  это zoporter**.
