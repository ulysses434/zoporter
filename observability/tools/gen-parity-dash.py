#!/usr/bin/env python3
"""Генератор дашборда zoporter-parity: сравнение zoporter vs node_exporter vs cAdvisor.

Каждая пара = панель с A=zoporter, B=node_exporter (и где есть — cAdvisor),
плюс отдельные панели-разности там, где важно видеть расхождение.
Вывод: grafana/provisioning/dashboards/zoporter/zoporter-parity.json
"""
import json, os

DS = {"type": "prometheus", "uid": "prometheus"}
Z = "zoporter_"  # фактический префикс метрик бинаря (см. примечание в README)
N = "node_"

_id = [0]
def nid():
    _id[0] += 1
    return _id[0]

def ts(title, unit, pairs, w=12, h=8, desc="", diff=None):
    """pairs: список (legend, expr). diff: список (legend, expr) для второй оси не делаем —
    расхождения отдельной панелью."""
    t = [{"refId": chr(65+i), "editorMode": "code", "expr": e,
          "legendFormat": lg, "range": True, "exemplar": False}
         for i, (lg, e) in enumerate(pairs)]
    return {
        "id": nid(), "type": "timeseries", "title": title, "description": desc,
        "datasource": DS, "gridPos": {"h": h, "w": w, "x": 0, "y": 0},
        "targets": t,
        "fieldConfig": {"defaults": {
            "unit": unit, "custom": {"drawStyle": "line", "lineWidth": 1,
                "fillOpacity": 8, "showPoints": "never", "spanNulls": True,
                "axisSoftMin": 0}}, "overrides": []},
        "options": {"legend": {"displayMode": "table", "placement": "bottom",
                    "calcs": ["mean", "max"]},
                    "tooltip": {"mode": "multi", "sort": "desc"}},
    }

def row(title):
    return {"id": nid(), "type": "row", "title": title, "collapsed": False,
            "gridPos": {"h": 1, "w": 24, "x": 0, "y": 0}, "panels": []}

def layout(panels):
    """Простая сетка 24: панели шириной w идут по две в ряд."""
    y = 0; x = 0; row_h = 0
    for p in panels:
        if p["type"] == "row":
            y += max(row_h, 1) if y else 0
            p["gridPos"]["y"] = y; row_h = 0; x = 0
            continue
        w = p["gridPos"]["w"]; h = p["gridPos"]["h"]
        p["gridPos"]["x"] = x; p["gridPos"]["y"] = y + max(row_h, 0)
        if x == 0 and w == 24:
            row_h = max(row_h, h); y += max(row_h, 1) if False else 0
            row_h = h; x = 0; continue
        row_h = max(row_h, h)
        x += w
        if x >= 24:
            y += row_h; x = 0; row_h = 0
    # второй проход проще: складываем построчно парами w=12, одинокие w=24
    return panels

def build():
    P = []
    G = 1073741824

    # ---------------- CPU ----------------
    P.append(row("CPU"))
    cpu_node = '100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[$__rate_interval])))'
    P.append(ts("CPU total %: zoporter (avg ядер) vs node_exporter", "percent", [
        ("zoporter avg ядер", f"avg({Z}cpu_usage_pct)"),
        ("node по idle", cpu_node),
        ("node busy-сумма", '100 * sum(rate(node_cpu_seconds_total{mode!~"idle|iowait|softirq|irq"}[$__rate_interval]))'),
    ], desc="zoporter считает % за свой тик по /proc/stat; node — rate по jiffies. Ожидание: расхождение < ~2 п.п. на коротких окнах."))
    P.append(ts("Δ CPU %: zoporter − node(idle)", "percent", [
        ("Δ", f"avg({Z}cpu_usage_pct) - {cpu_node}"),
    ]))
    P.append(ts("CPU по ядрам", "percent", [
        ("z cpu{{cpu}}", f"{Z}cpu_usage_pct"),
        ("n cpu{{cpu}}", '100 * (1 - rate(node_cpu_seconds_total{mode="idle"}[$__rate_interval]))'),
    ], desc="Легенды z/n чередуются по ядрам. zoporter округляет до 1%).", w=24))
    P.append(ts("CPU по режимам (ядро·сумма), rate", "s", [
        ("z {{mode}}", f"sum by(mode)(rate({Z}cpu_seconds_total[$__rate_interval]))"),
    ]))
    P.append(ts("CPU по режимам, rate — node_exporter", "s", [
        ("n {{mode}}", f"sum by(mode)(rate({N}cpu_seconds_total[$__rate_interval]))"),
    ], desc="Одинаковые шкалы — сравнение формы (user/system/iowait/steal)."))
    P.append(ts("iowait % и steal %", "percent", [
        ("z iowait", f"avg({Z}cpu_iowait_pct)"),
        ("n iowait", '100 * avg(rate(node_cpu_seconds_total{mode="iowait"}[$__rate_interval]))'),
        ("z steal", f"avg({Z}cpu_steal_pct)"),
        ("n steal", '100 * avg(rate(node_cpu_seconds_total{mode="steal"}[$__rate_interval]))'),
    ], desc="Среднее на ядро с обеих сторон (avg, не sum) — иначе у node шкала ×кол-во ядер."))
    P.append(ts("CPU total % — оба метода rate(idle), 2m", "percent", [
        ("zoporter rate", f"100 * (1 - avg(rate({Z}cpu_seconds_total{{mode=\"idle\"}}[2m])))"),
        ("node_exporter rate", '100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[2m])))'),
    ], desc="Один и тот же метод на обоих экспортёрах: расхождение → 0. Gauges выше расходятся из-за разных окон (тик 1 с vs rate)."))
    P.append(ts("schedstat busy/idle (s/s, сумма по ядрам)", "short", [
        ("z busy", f"sum(rate({Z}cpu_sched_busy_seconds_total[$__rate_interval]))"),
        ("n running", f"sum(rate({N}schedstat_running_seconds_total[$__rate_interval]))"),
        ("z idle", f"sum(rate({Z}cpu_sched_idle_seconds_total[$__rate_interval]))"),
        ("n waiting", f"sum(rate({N}schedstat_waiting_seconds_total[$__rate_interval]))"),
    ], desc="busy↔running — один и тот же счётчик /proc/schedstat (совпадают до долей секунды). idle (zoporter) и waiting (node) — разные определения, только для тренда."))

    # ---------------- Load ----------------
    P.append(row("Load average"))
    P.append(ts("LA kernel 1/5/15 мин", "short", [
        ("z {{window}}", f"{Z}load_seconds{{kind=\"kernel\"}}"),
        ("n load1", f"{N}load1"), ("n load5", f"{N}load5"), ("n load15", f"{N}load15"),
    ], desc="zoporter window=1m/5m/15m kind=kernel — тот же /proc/loadavg, ожидание Δ≈0."))
    P.append(ts("EWMA 10/30/60 с (фича zoporter, у node нет)", "short", [
        ("z {{window}}", f"{Z}load_seconds{{kind=\"ewma\"}}"),
    ]))
    P.append(ts("Мгновенно R+D vs procs_running+blocked", "short", [
        ("z instant R+D", f"{Z}load_instant_tasks"),
        ("n running+blocked", f"{N}procs_running + {N}procs_blocked"),
        ("n running", f"{N}procs_running"),
        ("n blocked", f"{N}procs_blocked"),
    ], desc="zoporter считает R+D из /proc/stat за тик; node — снапшот procs_running/blocked. Совпадение точное не обязано, порядок величин — обязан."))

    # ---------------- Память ----------------
    P.append(row("Память"))
    P.append(ts("Total / Free / Available, GiB", "bytes", [
        ("z total", f"{Z}memory_bytes{{kind=\"total\"}}"),
        ("n MemTotal", f"{N}memory_MemTotal_bytes"),
        ("z free", f"{Z}memory_bytes{{kind=\"free\"}}"),
        ("n MemFree", f"{N}memory_MemFree_bytes"),
        ("z available", f"{Z}memory_bytes{{kind=\"available\"}}"),
        ("n MemAvailable", f"{N}memory_MemAvailable_bytes"),
    ], desc="Ожидание: Δ точное (один источник — /proc/meminfo)."))
    P.append(ts("Buffers/Cached/Anon/Shmem/Reclaimable", "bytes", [
        ("z buffers", f"{Z}memory_bytes{{kind=\"buffers\"}}"),
        ("n Buffers", f"{N}memory_Buffers_bytes"),
        ("z cached", f"{Z}memory_bytes{{kind=\"cached\"}}"),
        ("n Cached", f"{N}memory_Cached_bytes"),
        ("z anon", f"{Z}memory_bytes{{kind=\"anon\"}}"),
        ("n AnonPages", f"{N}memory_AnonPages_bytes"),
        ("z shmem", f"{Z}memory_bytes{{kind=\"shmem\"}}"),
        ("n Shmem", f"{N}memory_Shmem_bytes"),
        ("z reclaimable", f"{Z}memory_bytes{{kind=\"reclaimable\"}}"),
        ("n SReclaimable", f"{N}memory_SReclaimable_bytes"),
    ]))
    P.append(ts("Swap, Dirty, Writeback", "bytes", [
        ("z swap_total", f"{Z}memory_bytes{{kind=\"swap_total\"}}"),
        ("n SwapTotal", f"{N}memory_SwapTotal_bytes"),
        ("z swap_free", f"{Z}memory_bytes{{kind=\"swap_free\"}}"),
        ("n SwapFree", f"{N}memory_SwapFree_bytes"),
        ("z dirty", f"{Z}memory_bytes{{kind=\"dirty\"}}"),
        ("n Dirty", f"{N}memory_Dirty_bytes"),
        ("z writeback", f"{Z}memory_bytes{{kind=\"writeback\"}}"),
        ("n Writeback", f"{N}memory_Writeback_bytes"),
    ]))
    P.append(ts("Used % памяти: (total−available)/total", "percent", [
        ("zoporter", f"100 * (1 - {Z}memory_bytes{{kind=\"available\"}} / ignoring(kind) {Z}memory_bytes{{kind=\"total\"}})"),
        ("node_exporter", f"100 * (1 - {N}memory_MemAvailable_bytes / {N}memory_MemTotal_bytes)"),
    ]))
    P.append(ts("Δ Available (байт): zoporter − node", "bytes", [
        ("Δ available", f"{Z}memory_bytes{{kind=\"available\"}} - on() {N}memory_MemAvailable_bytes"),
        ("Δ total", f"{Z}memory_bytes{{kind=\"total\"}} - on() {N}memory_MemTotal_bytes"),
    ], desc="Ожидание: ровно 0 — оба читают /proc/meminfo. Скрепка on(): по одной серии с каждой стороны (instance у таргетов разные)."))

    # ---------------- Диск ----------------
    P.append(row("Диск (diskstats)"))
    P.append(ts("Read, B/s по устройствам", "Bps", [
        ("z {{device}}", f"rate({Z}disk_read_bytes_total[$__rate_interval])"),
        ("n {{device}}", f"rate({N}disk_read_bytes_total[$__rate_interval])"),
    ]))
    P.append(ts("Write, B/s по устройствам", "Bps", [
        ("z {{device}}", f"rate({Z}disk_write_bytes_total[$__rate_interval])"),
        ("n {{device}}", f"rate({N}disk_written_bytes_total[$__rate_interval])"),
    ]))
    P.append(ts("IOPS (read+write)", "opm" if False else "reqps", [
        ("z {{device}}", f"sum by(device)(rate({Z}disk_reads_total[$__rate_interval]) + rate({Z}disk_writes_total[$__rate_interval]))"),
        ("n {{device}}", f"sum by(device)(rate({N}disk_reads_completed_total[$__rate_interval]) + rate({N}disk_writes_completed_total[$__rate_interval]))"),
    ]))
    P.append(ts("%util: zoporter vs rate(io_time)·100", "percent", [
        ("z {{device}}", f"{Z}disk_io_util_pct"),
        ("n {{device}}", f"100 * rate({N}disk_io_time_seconds_total[$__rate_interval])"),
    ], desc="zoporter считает util за свой тик (может показывать вспышки шире), node — rate за окно."))
    P.append(ts("in-flight vs io_now", "short", [
        ("z {{device}}", f"{Z}disk_inflight"),
        ("n {{device}}", f"{N}disk_io_now"),
    ]))
    P.append(ts("await, мс: zoporter vs weighted/IOPS у node", "ms", [
        ("z {{device}}", f"{Z}disk_await_ms"),
        ("n {{device}}", f"1000 * rate({N}disk_io_time_weighted_seconds_total[$__rate_interval]) / "
                          f"clamp_min(rate({N}disk_reads_completed_total[$__rate_interval]) + rate({N}disk_writes_completed_total[$__rate_interval]), 0.01)"),
    ], desc="zoporter: Δ(rq_ticks)/Δops за тик. node: weighted io_time / IOPS. На NVMe без нагрузки await≈0 у обоих."))
    P.append(ts("io_time counter (суммарно, с)", "s", [
        ("z {{device}}", f"{Z}disk_io_time_seconds_total"),
        ("n {{device}}", f"{N}disk_io_time_seconds_total"),
    ], desc="Счётчики из одного поля /proc/diskstats — ожидание: полное совпадение."))
    P.append(ts("queue_avg vs rate(io_time) — глубина очереди", "short", [
        ("z {{device}}", f"{Z}disk_queue_avg"),
        ("n {{device}}", f"rate({N}disk_io_time_seconds_total[$__rate_interval])"),
    ]))

    # ---------------- Файловые системы ----------------
    P.append(row("Файловые системы (statvfs vs statfs)"))
    node_fs = f'{N}filesystem_size_bytes{{fstype!~"tmpfs|overlay|squashfs|autofs"}}'
    P.append(ts("used ratio по mountpoint", "percentunit", [
        ("z {{mountpoint}}", f"{Z}filesystem_used_ratio"),
        ("n {{mountpoint}}", f"1 - {N}filesystem_avail_bytes{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}} / {node_fs}"),
    ], desc="zoporter: f_blocks−f_bavail vs f_blocks (statvfs, real). node: avail/size (statfs). Ожидание: одинаково для ext4; для vfat/nfs возможны мелкие расхождения."))
    P.append(ts("size_bytes по mountpoint", "bytes", [
        ("z {{mountpoint}}", f"{Z}filesystem_size_bytes"),
        ("n {{mountpoint}}", node_fs),
    ]))
    P.append(ts("Δ used (байт): zoporter_used − (size−avail)_node", "bytes", [
        ("Δ {{mountpoint}}", f"{Z}filesystem_used_bytes - on(mountpoint) "
                             f"({N}filesystem_size_bytes - {N}filesystem_avail_bytes)"),
    ], desc="Ожидание: 0…несколько МБ (резерв ext4 для root учитывается одинаково, если оба на f_bfree/f_bavail — смотри описание панели ratio)."))
    P.append(ts("Inode used % (v0.6.0)", "percent", [
        ("z {{mountpoint}}", f"100 * (1 - {Z}filesystem_files_free / {Z}filesystem_files_total)"),
        ("n {{mountpoint}}", f"100 * (1 - {N}filesystem_files_free{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}} / {N}filesystem_files{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}})"),
    ], desc="«Диск 40% занят, а писать нечем» — классика ext4 с миллионами мелких файлов. Alerт: > 90%."))

    # ---------------- Сеть ----------------
    P.append(row("Сеть (netdev)"))
    ndev = 'device!~"veth.*|br-.*|docker.*|virbr.*|lo"'
    P.append(ts("RX, B/s по устройствам", "Bps", [
        ("z {{device}}", f"rate({Z}net_bytes_total{{direction=\"rx\"}}[$__rate_interval])"),
        ("n {{device}}", f"rate({N}network_receive_bytes_total{{{ndev}}}[$__rate_interval])"),
    ]))
    P.append(ts("TX, B/s по устройствам", "Bps", [
        ("z {{device}}", f"rate({Z}net_bytes_total{{direction=\"tx\"}}[$__rate_interval])"),
        ("n {{device}}", f"rate({N}network_transmit_bytes_total{{{ndev}}}[$__rate_interval])"),
    ]))
    P.append(ts("Пакеты RX+TX, п/с (топ-устройства)", "pps", [
        ("z {{device}}", f"sum by(device)(rate({Z}net_packets_total[$__rate_interval]))"),
        ("n {{device}}", f"rate({N}network_receive_packets_total{{{ndev}}}[$__rate_interval]) + rate({N}network_transmit_packets_total{{{ndev}}}[$__rate_interval])"),
    ]))
    P.append(ts("Ошибки+дропы (counter)", "short", [
        ("z errs {{device}}", f"{Z}net_errs_total"),
        ("n rx_errs {{device}}", f"{N}network_receive_errs_total{{{ndev}}}"),
        ("z drops {{device}}", f"{Z}net_drops_total"),
        ("n rx_drop {{device}}", f"{N}network_receive_drop_total{{{ndev}}}"),
    ]))
    P.append(ts("Деградация TCP (v0.6.0, snmp/netstat)", "pps", [
        ("z retrans", f"rate({Z}net_tcp_retrans_segs_total[$__rate_interval])"),
        ("n retrans", f"rate({N}netstat_Tcp_RetransSegs[$__rate_interval])"),
        ("z listen_overflows", f"rate({Z}net_tcp_listen_overflows_total[$__rate_interval])"),
        ("n listen_overflows", f"rate({N}netstat_TcpExt_ListenOverflows[$__rate_interval])"),
    ], desc="Ретраны = гниющая сеть/перегрузка линка; listen_overflows = приложение не успевает accept (лечится somaxconn/backlog)."))

    # ---------------- Частоты ----------------
    P.append(row("Частоты CPU (cpufreq)"))
    P.append(ts("scaling_frequency, среднее по ядрам", "hertz", [
        ("zoporter", f"avg({Z}cpu_scaling_frequency_hertz)"),
        ("node_exporter", f"avg({N}cpu_scaling_frequency_hertz)"),
    ]))
    P.append(ts("scaling min/max по политикам", "hertz", [
        ("z {{policy}} min", f"avg by(policy)({Z}cpu_scaling_frequency_min_hertz)"),
        ("n avg min", f"avg({N}cpu_scaling_frequency_min_hertz)"),
        ("z {{policy}} max", f"avg by(policy)({Z}cpu_scaling_frequency_max_hertz)"),
        ("n avg max", f"avg({N}cpu_scaling_frequency_max_hertz)"),
    ], desc="zoporter группирует по DVFS-политике (policy), node — по ядрам cpu без policy-лейбла (amd-pstate); сравниваем среднее."))
    P.append(ts("measured частоты и governed perf (фича zoporter)", "hertz", [
        ("z {{cpu}} min", f"{Z}cpu_frequency_min_hertz"),
        ("z {{cpu}} max", f"{Z}cpu_frequency_max_hertz"),
        ("z {{cpu}} perf·1e9", f"{Z}cpu_frequency_performance_governed * 1000000000"),
    ], desc="По /proc/cpuinfo 'cpu MHz' за тик — у node_exporter такого нет (aperfmperf не читает)."))

    # ---------------- Температура ----------------
    P.append(row("Температура и охлаждение (hwmon)"))
    P.append(ts("Температуры, °C", "celsius", [
        ("z {{chip}} {{input}} {{label}}", f"{Z}temperature_celsius"),
        ("n {{chip}} {{sensor}}", f"{N}hwmon_temp_celsius"),
    ], desc="zoporter: chip+input(+label) из /sys/class/thermal+hwmon; node: hwmon chip+sensor (имена чипов длиннее: nvme_nvme0 ↔ nvme, thermal_thermal_zone0 ↔ acpitz)."))
    P.append(ts("Вентиляторы, rpm + ШИМ %", "rpm", [
        ("z {{chip}} {{input}}", f"{Z}fan_rpm"),
        ("n {{chip}} {{sensor}}", f"{N}hwmon_fan_rpm"),
    ]))
    P.append(ts("ШИМ duty (фича zoporter)", "percent", [
        ("z {{chip}} {{input}}", f"{Z}fan_pwm_duty"),
    ], desc="node_exporter hwmon не отдаёт pwm; у zoporter — отдельная метрика."))
    P.append(ts("thermal_throttle события (фича zoporter)", "short", [
        ("z throttle {{cpu}}", f"rate({Z}cpu_frequency_thermal_throttle_seconds_total[$__rate_interval])"),
    ], desc="Если метрики нет — троттлинга не было; панель может быть пустой (это ок)."))

    # ---------------- Системные счётчики ----------------
    P.append(row("Системные счётчики"))
    P.append(ts("uptime, с", "s", [
        ("zoporter", f"{Z}uptime_seconds"),
        ("node (time − boot_time)", f"time() - {N}boot_time_seconds"),
    ], desc="Ожидание: Δ < 1 с."))
    P.append(ts("Swap in/out, rate", "short", [
        ("z pswpin", f"rate({Z}vmstat_total{{field=\"pswpin\"}}[$__rate_interval])"),
        ("n pswpin", f"rate({N}vmstat_pswpin[$__rate_interval])"),
        ("z pswpout", f"rate({Z}vmstat_total{{field=\"pswpout\"}}[$__rate_interval])"),
        ("n pswpout", f"rate({N}vmstat_pswpout[$__rate_interval])"),
    ]))
    P.append(ts("Reclaim: pgscan/pgsteal kswapd + oom_kill, rate", "short", [
        ("z {{field}}", f"rate({Z}vmstat_total{{field=~\"pgscan_kswapd|pgsteal_kswapd|oom_kill|allocstall_normal\"}}[$__rate_interval])"),
        ("n pgscan_kswapd", f"rate({N}vmstat_pgscan_kswapd[$__rate_interval])"),
        ("n pgsteal_kswapd", f"rate({N}vmstat_pgsteal_kswapd[$__rate_interval])"),
        ("n oom_kill", f"rate({N}vmstat_oom_kill[$__rate_interval])"),
    ], desc="vmstat-стресс-индикаторы; node запущен с расширенным --collector.vmstat.fields (pgscan/pgsteal/allocstall). У zoporter pgpg*/pgfault нет — задел в roadmap."))
    P.append(ts("Хостовый PSI: some avg10, % (v0.6.0)", "percent", [
        ("z cpu", f"{Z}psi_some_avg10{{resource=\"cpu\"}}"),
        ("z memory", f"{Z}psi_some_avg10{{resource=\"memory\"}}"),
        ("z io", f"{Z}psi_some_avg10{{resource=\"io\"}}"),
    ], desc="Прямые stall-метрики /proc/pressure (ядро ≥4.20): какой процент времени задачи стоят. vmstat-слой выше — fallback для старых ядер. У node_exporter только total-секунды без avg — сравнивай rate()."))
    P.append(ts("context switches / forks (только node)", "reqps", [
        ("n ctxsw", f"rate({N}context_switches_total[$__rate_interval])"),
        ("n forks", f"rate({N}forks_total[$__rate_interval])"),
    ], desc="zoporter эти счётчики /proc/stat и /proc/stat:procs_created пока не экспортирует — отмечено как разрыв."))

    # ---------------- Стоимость ----------------
    P.append(row("Себестоимость экспортёра"))
    cad = lambda metric: f'label_replace(container_{metric}{{name!="",image!=""}}, "short", "$1", "id", ".*[/-]([0-9a-f]{{12}})[0-9a-f]{{52}}.*$")'
    P.append(ts("Контейнеры: CPU counter (cgroup v2 vs cAdvisor)", "s", [
        ("z {{kind}} {{id}}", f"sum by(kind,id)(rate({Z}container_cpu_seconds_total[$__rate_interval]))"),
        ("n {{short}}", f"sum by(short)(rate({cad('cpu_usage_seconds_total')}[$__rate_interval]))"),
    ], desc="zoporter читает cpu.stat напрямую из cgroup v2; cAdvisor — тот же источник, но через свой парсер. Ключ: первые 12 hex контейнера."))
    P.append(ts("Контейнеры: память, байт", "bytes", [
        ("z {{kind}} {{id}} (usage)", f"{Z}container_memory_usage_bytes"),
        ("n {{short}} (working set)", f"sum by(short)({cad('memory_working_set_bytes')})"),
        ("z {{kind}} {{id}} (rss=anon)", f"{Z}container_memory_rss_bytes"),
        ("n {{short}} (rss)", cad("memory_rss")),
    ], desc="usage=memory.current (anon+cache+slab кгрупа) против working set cAdvisor: ожидаем z ≥ n на величину page cache. rss=anon из memory.stat — должен совпадать с cAdvisor rss."))
    P.append(ts("Контейнеры: throttling CFS-квоты (v0.6.0)", "s", [
        ("z {{kind}} {{id}} throttled s/s", f"sum by(kind,id)(rate({Z}container_cpu_throttled_seconds_total[$__rate_interval]))"),
        ("n {{short}} throttled s/s", f"sum by(short)(rate({cad('cpu_cfs_throttled_seconds_total')})[$__rate_interval])"),
    ], desc="Под упёрся в CPU limit: ядро принудительно выключает cgroup до конца периода. Серия zoporter существует только при ненулевом throttled — отсутствие = не тырится."))

    P.append(ts("Длительность сбора: collect_duration vs scrape_duration", "s", [
        ("zoporter collect", f"{Z}collect_duration_seconds"),
    ], desc="У node_exporter v1.8 per-scrape duration не экспортируется без доп. hook'ов — сравниваем только кривую zoporter (типично < 1 мс) и реальное потребление ниже."))
    P.append(ts("CPU экспортёров, % ядра", "percent", [
        ("zoporter (collect s/s)", f"100 * rate({Z}collect_duration_seconds[$__rate_interval])"),
        ("node_exporter process_cpu", f"100 * rate(process_cpu_seconds_total{{job=\"node-exporter\"}}[$__rate_interval])"),
    ], desc="zoporter: доля времени в коллекторах. node: реальный процессор всех горутин (скрейп-обработчик тоже). Ожидание: обе доли порядка десятых долей %."))
    P.append(ts("RAM экспортёров, байт", "bytes", [
        ("node_exporter RSS (process)", f"process_resident_memory_bytes{{job=\"node-exporter\"}}"),
        ("node-exporter RSS (cAdvisor)", 'container_memory_rss{name="zt-node-exporter", id!="/"}'),
    ], desc="process RSS против cAdvisor-наблюдения за тем же контейнером — заодно перекрёстная проверка cAdvisor."))
    P.append(ts("tick / failures (самочувствие zoporter)", "short", [
        ("ticks/s", f"rate({Z}ticks_total[$__rate_interval])"),
        ("failures/s", f"rate({Z}collect_failures_total[$__rate_interval])"),
        ("interval, с", f"{Z}sample_interval_seconds"),
    ]))
    P.append(ts("RSS экспортёров, байт (cAdvisor видит контейнеры; zoporter — вне docker)", "bytes", [
        ("node-exporter RSS", f'container_memory_rss{{name="zt-node-exporter", id!="/"}}'),
        ("cadvisor RSS", f'container_memory_rss{{name="zt-cadvisor", id!="/"}}'),
    ], desc="zoporter живёт вне docker — его RSS/VmRSS считаем скриптом compare-exporters.py напрямую из /proc."))

    panels = []
    # layout: row -> full width; panels w=12 пачками по 2
    y = 0; col = 0; h_row = 0
    for p in P:
        if p["type"] == "row":
            if h_row:
                y += h_row; h_row = 0
            p["gridPos"].update({"x": 0, "y": y, "h": 1, "w": 24})
            y += 1; col = 0
            panels.append(p)
            continue
        w = p["gridPos"]["w"]
        if w == 24:
            if h_row:
                y += h_row; h_row = 0; col = 0
            p["gridPos"].update({"x": 0, "y": y, "w": 24})
            y += p["gridPos"]["h"]
        else:
            p["gridPos"].update({"x": col * 12, "y": y})
            h_row = max(h_row, p["gridPos"]["h"])
            col += 1
            if col == 2:
                y += h_row; h_row = 0; col = 0
        panels.append(p)
    if h_row:
        y += h_row

    return {
        "uid": "zoporter-parity", "title": "Zoporter ⇄ Экспортёры — паритет",
        "tags": ["zoporter", "parity"], "timezone": "browser",
        "editable": True, "refresh": "10s", "time": {"from": "now-30m", "to": "now"},
        "schemaVersion": 39, "version": 1,
        "annotations": {"list": []}, "templating": {"list": []},
        "panels": panels,
        "description": "Попарное сравнение zoporter и node_exporter (плюс cAdvisor для RSS контейнеров) по всем экспортируемым сигналам.",
    }

def main():
    dash = build()
    out = os.path.join(os.path.dirname(__file__), "..",
                       "grafana", "provisioning", "dashboards", "zoporter",
                       "zoporter-parity.json")
    out = os.path.realpath(out)
    with open(out, "w", encoding="utf-8") as f:
        json.dump(dash, f, ensure_ascii=False, indent=1)
    print(f"wrote {out}: {len(dash['panels'])} panels/rows")

if __name__ == "__main__":
    main()
