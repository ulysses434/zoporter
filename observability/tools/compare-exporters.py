#!/usr/bin/env python3
"""compare-exporters.py — аналитика паритета zoporter vs node_exporter vs cAdvisor.

Для каждой пары метрик (одно физическое величина, разные экспортёры) считает по
range-окну: медиану и p95 абсолютного расхождения |A−B| и медиану относительного
|A−B|/|B|. Разрез по join-лейблам (cpu/device/mountpoint…). Плюс раздел
«себестоимость»: RSS/CPU самого zoporter из /proc против node_exporter process_*
и перекрёсток cAdvisor vs process RSS.

Использование: python3 compare-exporters.py [--window 30m] [--step 10s]
Отчёт: ../compare-report.md
"""
import argparse, json, math, os, re, statistics, sys, time, urllib.parse, urllib.request

VM = "http://127.0.0.1:8428"

# ---------------------------------------------------------------- VM helpers
def q_instant(expr):
    url = VM + "/api/v1/query?" + urllib.parse.urlencode({"query": expr})
    return json.load(urllib.request.urlopen(url))["data"]["result"]

def q_range(expr, start, end, step):
    url = VM + "/api/v1/query_range?" + urllib.parse.urlencode(
        {"query": expr, "start": start, "end": end, "step": step})
    return json.load(urllib.request.urlopen(url))["data"]["result"]

def index_series(res, join):
    """key tuple -> {ts: value}"""
    out = {}
    for s in res:
        m = s["metric"]
        key = tuple(m.get(l, "") for l in join) if join else ()
        d = out.setdefault(key, {})
        for ts, v in s["values"]:
            d[float(ts)] = float(v)
    return out

# ---------------------------------------------------------------- stats
def pair_stats(ea, eb, join, start, end, step):
    ra, rb = q_range(ea, start, end, step), q_range(eb, start, end, step)
    if not ra or not rb:
        return None, ("нет данных: " + ("A" if not ra else "") + ("/" if not ra and not rb else "") + ("B" if not rb else ""))
    A, B = index_series(ra, join), index_series(rb, join)
    keys = set(A) & set(B)
    if not keys:
        return None, f"нет общих ключей ({len(A)}×{len(B)})"
    adiffs, pdiffs, ratio = [], [], []
    n = 0
    for k in keys:
        common = set(A[k]) & set(B[k])
        for t in common:
            a, b = A[k][t], B[k][t]
            adiffs.append(abs(a - b)); n += 1
            scale = max(abs(a), abs(b))
            if scale > 1e-9:
                pdiffs.append(abs(a - b) / scale * 100)
            if abs(b) > 1e-9:
                ratio.append(a / b)
    if not adiffs:
        return None, "нет совпадающих таймстемпов"
    adiffs.sort(); pdiffs.sort()
    def pct(arr, p):
        return arr[min(len(arr) - 1, int(len(arr) * p))]
    med_p = statistics.median(pdiffs) if pdiffs else 0.0
    st = {"keys": len(keys), "pts": n,
          "med_abs": statistics.median(adiffs), "p95_abs": pct(adiffs, 0.95),
          "med_pct": med_p, "max_pct": max(pdiffs) if pdiffs else 0.0,
          "ratio": statistics.median(ratio) if ratio else 1.0}
    if st["med_pct"] <= 1.0 or st["med_abs"] == 0:
        st["verdict"] = "✅ точное"
    elif st["med_pct"] <= 5.0:
        st["verdict"] = "🟢 близкое"
    elif st["med_pct"] <= 20.0:
        st["verdict"] = "🟡 расходится"
    else:
        st["verdict"] = "🔴 разное"
    if not (0.5 <= st["ratio"] <= 2.0) and not st["verdict"].startswith("✅"):
        st["verdict"] = "🔴 шкала"
    return st, None

def fmt(v, unit):
    if unit == "bytes":
        for s, k in (("Gi", 2**30), ("Mi", 2**20), ("Ki", 2**10), ("", 1)):
            if abs(v) >= k: return f"{v/k:.3g}{s}"
        return f"{v:.3g}"
    if unit in ("Bps",):
        for s, k in (("MB/s", 2**20), ("KB/s", 2**10), ("B/s", 1)):
            if abs(v) >= k: return f"{v/k:.3g} {s}"
        return "0 B/s"
    suf = {"percent": "%", "ratio": "", "hertz": " Гц", "celsius": "°C",
           "ms": " мс", "s": " с", "pps": " п/с", "reqps": "/с", "rpm": ""}.get(unit, "")
    if unit == "hertz" and abs(v) > 1e6: return f"{v/1e9:.2f} ГГц"
    return f"{v:.3g}{suf}"

# ---------------------------------------------------------------- pairs
Z, N = "zoporter_", "node_"
RI = "[$__RI]"
def ri(expr, w):  # подставить окно rate
    return expr.replace("$__RI", f"[{w}]")

def build_pairs(win):
    P = []
    RATE = "2m"  # короткие окна rate: длинные окна сглаживают всплески у экспортёров по-разному
    def add(name, unit, a, b, join=(), tol=None, info=False):
        P.append((name, unit, ri(a, RATE), ri(b, RATE), join, tol, info))
    # CPU
    add("CPU total % (тик 1с vs rate 1м — методно отличаются)", "percent",
        f"avg({Z}cpu_usage_pct)",
        '100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}$__RI)))', info=True)
    add("CPU total % (оба через rate idle)", "percent",
        f'100 * (1 - avg(rate({Z}cpu_seconds_total{{mode="idle"}}$__RI)))',
        '100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}$__RI)))')
    add("CPU по ядрам % (тик 1с vs rate 1м)", "percent",
        f"{Z}cpu_usage_pct",
        '100 * (1 - rate(node_cpu_seconds_total{mode="idle"}$__RI))', join=("cpu",), info=True)
    add("CPU iowait % (среднее на ядро)", "percent",
        f"avg({Z}cpu_iowait_pct)",
        '100 * avg(rate(node_cpu_seconds_total{mode="iowait"}$__RI))', tol=1.0)
    add("schedstat busy vs running (с/с)", "s",
        f"sum(rate({Z}cpu_sched_busy_seconds_total$__RI))",
        f"sum(rate({N}schedstat_running_seconds_total$__RI))")
    add("schedstat idle vs waiting (разные определения)", "s",
        f"sum(rate({Z}cpu_sched_idle_seconds_total$__RI))",
        f"sum(rate({N}schedstat_waiting_seconds_total$__RI))", info=True)
    # Load
    add("LA 1м", "short", f'{Z}load_seconds{{kind="kernel",window="1m"}}', f"{N}load1")
    add("LA 5м", "short", f'{Z}load_seconds{{kind="kernel",window="5m"}}', f"{N}load5")
    add("LA 15м", "short", f'{Z}load_seconds{{kind="kernel",window="15m"}}', f"{N}load15")
    add("Мгновенно R+D vs running+blocked (шум снапшота)", "short",
        f"{Z}load_instant_tasks", f"{N}procs_running + {N}procs_blocked", tol=4)
    # Память
    for kind, nm in [("total","MemTotal"),("free","MemFree"),("available","MemAvailable"),
                     ("buffers","Buffers"),("cached","Cached"),("anon","AnonPages"),
                     ("shmem","Shmem"),("reclaimable","SReclaimable"),
                     ("swap_total","SwapTotal"),("swap_free","SwapFree"),
                     ("dirty","Dirty"),("writeback","Writeback")]:
        add(f"Память: {kind} vs {nm}", "bytes",
            f'{Z}memory_bytes{{kind="{kind}"}}', f"{N}memory_{nm}_bytes")
    add("Память used %", "percent",
        f'100 * (1 - {Z}memory_bytes{{kind="available"}} / ignoring(kind) {Z}memory_bytes{{kind="total"}})',
        f"100 * (1 - {N}memory_MemAvailable_bytes / {N}memory_MemTotal_bytes)")
    # Диск
    add("Диск read B/s", "Bps",
        f"rate({Z}disk_read_bytes_total$__RI)", f"rate({N}disk_read_bytes_total$__RI)", join=("device",))
    add("Диск write B/s", "Bps",
        f"rate({Z}disk_write_bytes_total$__RI)", f"rate({N}disk_written_bytes_total$__RI)", join=("device",))
    add("Диск IOPS", "reqps",
        f"sum by(device)(rate({Z}disk_reads_total$__RI) + rate({Z}disk_writes_total$__RI))",
        f"sum by(device)(rate({N}disk_reads_completed_total$__RI) + rate({N}disk_writes_completed_total$__RI))", join=("device",))
    add("Диск io_time counter (с)", "s",
        f"{Z}disk_io_time_seconds_total", f"{N}disk_io_time_seconds_total", join=("device",))
    add("Диск inflight vs io_now", "short",
        f"{Z}disk_inflight", f"{N}disk_io_now", join=("device",))
    # ФС
    add("ФС used ratio", "ratio",
        f"{Z}filesystem_used_ratio",
        f"1 - {N}filesystem_avail_bytes{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}} / {N}filesystem_size_bytes{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}}",
        join=("mountpoint",))
    add("ФС size", "bytes",
        f"{Z}filesystem_size_bytes",
        f"{N}filesystem_size_bytes{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}}", join=("mountpoint",))
    # Сеть
    nd = 'device!~"veth.*|br-.*|docker.*|virbr.*|lo"'
    add("Сеть RX B/s (фаза скрейпа на burst'ах)", "Bps",
        f'rate({Z}net_bytes_total{{direction="rx"}}$__RI)',
        f"rate({N}network_receive_bytes_total{{{nd}}}$__RI)", join=("device",), info=True)
    add("Сеть TX B/s (фаза скрейпа на burst'ах)", "Bps",
        f'rate({Z}net_bytes_total{{direction="tx"}}$__RI)',
        f"rate({N}network_transmit_bytes_total{{{nd}}}$__RI)", join=("device",), info=True)
    add("Сеть сырой counter (байты с загрузки)", "bytes",
        f"{Z}net_bytes_total",
        f'label_replace({N}network_receive_bytes_total{{{nd}}},"direction","rx","","") '
        f'or label_replace({N}network_transmit_bytes_total{{{nd}}},"direction","tx","","")',
        join=("device", "direction"))
    add("Сеть пакеты RX+TX п/с", "pps",
        f"sum by(device)(rate({Z}net_packets_total$__RI))",
        f"sum by(device)(rate({N}network_receive_packets_total{{{nd}}}$__RI) + rate({N}network_transmit_packets_total{{{nd}}}$__RI))", info=True,
        join=("device",))
    # Частоты
    add("scaling freq avg (разница фаз опроса)", "hertz",
        f"avg({Z}cpu_scaling_frequency_hertz)", f"avg({N}cpu_scaling_frequency_hertz)", info=True)
    # vmstat
    add("vmstat pswpin rate", "reqps",
        f'rate({Z}vmstat_total{{field="pswpin"}}$__RI)', f"rate({N}vmstat_pswpin$__RI)")
    add("vmstat pswpout rate", "reqps",
        f'rate({Z}vmstat_total{{field="pswpout"}}$__RI)', f"rate({N}vmstat_pswpout$__RI)")
    add("vmstat pgscan_kswapd rate", "reqps",
        f'rate({Z}vmstat_total{{field="pgscan_kswapd"}}$__RI)', f"rate({N}vmstat_pgscan_kswapd$__RI)")
    # uptime
    add("uptime (с)", "s", f"{Z}uptime_seconds", f"time() - {N}boot_time_seconds")
    add("boot time (epoch btime vs node boot_time)", "s",
        f"{Z}boot_time_seconds", f"{N}boot_time_seconds")
    # сетевая деградация (v0.6.0): snmp/netstat счётчики
    add("TCP retrans segs", "pps",
        f"rate({Z}net_tcp_retrans_segs_total$__RI)",
        f"rate({N}netstat_Tcp_RetransSegs$__RI)")
    add("TCP listen overflows (переполнение accept-очереди)", "pps",
        f"rate({Z}net_tcp_listen_overflows_total$__RI)",
        f"rate({N}netstat_TcpExt_ListenOverflows$__RI)")
    # inode'ы (v0.6.0)
    add("ФС files free (inodes)", "short",
        f"{Z}filesystem_files_free",
        f"{N}filesystem_files_free{{fstype!~\"tmpfs|overlay|squashfs|autofs\"}}", join=("mountpoint",))
    # cAdvisor cross-check: RSS node-exporter
    add("RSS node_exporter: process vs cAdvisor (разные методики учёта)", "bytes",
        'process_resident_memory_bytes{job="node-exporter"}',
        'container_memory_rss{name="zt-node-exporter", id!="/"}', info=True)
    # Контейнеры: cgroup v2 напрямую vs cAdvisor — join по первым 12 hex id
    # id cAdvisor = "/system.slice/docker-<64hex>.scope" — берём ПЕРВЫЕ 12 hex
    cadj = lambda m: ('label_replace(container_%s{name!="",image!=""}, "id", "$1", '
                      '"id", ".*[/-]([0-9a-f]{12})[0-9a-f]{52}.*$")' % m)
    add("Контейнер cpu counter (cgroup vs cAdvisor)", "s",
        f"{Z}container_cpu_seconds_total", cadj("cpu_usage_seconds_total"), join=("id",))
    add("Контейнер memory usage (cgroup vs cAdvisor)", "bytes",
        f"{Z}container_memory_usage_bytes", cadj("memory_usage_bytes"), join=("id",))
    add("Контейнер memory rss=anon vs cAdvisor rss", "bytes",
        f"{Z}container_memory_rss_bytes", cadj("memory_rss"), join=("id",))
    return P

# ---------------------------------------------------------------- self cost
def zoporter_self():
    pids = []
    for p in os.listdir("/proc"):
        if p.isdigit():
            try:
                with open(f"/proc/{p}/comm") as f:
                    if f.read().startswith("zoporter"):
                        pids.append(p)
            except OSError:
                pass
    if not pids:
        return None

    def cmdline(p):
        try:
            with open(f"/proc/{p}/cmdline", "rb") as f:
                return f.read().replace(b"\0", b" ").decode(errors="replace")
        except OSError:
            return ""

    # стендовый zoporter крутится контейнером с --path-rootfs: мерим именно
    # его, а не первый попавшийся dev-запуск (быв. баг: считал чужой процесс)
    pref = [p for p in pids if "--path-rootfs" in cmdline(p)]
    pid = (pref or pids)[0]
    def snap():
        with open(f"/proc/{pid}/stat") as f:
            parts = f.read().rsplit(") ", 1)[1].split()
        utime, stime = int(parts[11]), int(parts[12])
        rss_pages = int(parts[21])
        return utime + stime, rss_pages * os.sysconf("SC_PAGE_SIZE")
    t0, r0 = snap(); time.sleep(3); t1, r1 = snap()
    hz = os.sysconf("SC_CLK_TCK")
    try:
        exe = os.path.realpath(f"/proc/{pid}/exe")
    except OSError:
        exe = ""
    return {"pid": pid, "cpu_pct": (t1 - t0) / hz / 3 * 100, "rss": r1, "exe": exe}

# ---------------------------------------------------------------- main
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--window", default="30m")
    ap.add_argument("--step", default="10s")
    args = ap.parse_args()
    wm = re.fullmatch(r"(\d+)([smh])", args.window)
    secs = int(wm.group(1)) * {"s": 1, "m": 60, "h": 3600}[wm.group(2)]
    step = re.sub(r"(\D)", "", args.step) or "10"
    step = int(step) * (1 if args.step.endswith("s") else 60)
    end = time.time(); start = end - secs

    lines = [f"# Паритет экспортёров: zoporter vs node_exporter (vs cAdvisor)",
             f"",
             f"Окно: {args.window}, шаг: {args.step}s, снимок: {time.strftime('%Y-%m-%d %H:%M', time.localtime(end))}",
             f"",
             f"| Метрика | ключей | точек | медиана \\|Δ\\| | p95 \\|Δ\\| | медиана \\|Δ\\|% | вердикт |",
             f"|---|---|---|---|---|---|---|"]
    ok = warn = bad = skipped = 0
    for name, unit, ea, eb, join, tol, info in build_pairs(f"{secs}s"):
        try:
            st, err = pair_stats(ea, eb, join, start, end, step)
        except Exception as e:
            st, err = None, str(e)[:80]
        if st is None:
            skipped += 1
            lines.append(f"| {name} | — | — | — | — | — | ⚪ {err} |")
            continue
        if tol is not None and st["med_abs"] <= tol:
            st["verdict"] = "✅ в норме"
        if info:
            st["verdict"] = "ℹ️ ожидаемо"
            warn += 1
            lines.append(f"| {name} | {st['keys']} | {st['pts']} | {fmt(st['med_abs'], unit)} "
                         f"| {fmt(st['p95_abs'], unit)} | {st['med_pct']:.2f}% | {st['verdict']} |")
            continue
        ok += st["verdict"].startswith("✅"); warn += st["verdict"].startswith("🟢") or st["verdict"].startswith("🟡")
        bad += st["verdict"].startswith("🔴")
        lines.append(f"| {name} | {st['keys']} | {st['pts']} | {fmt(st['med_abs'], unit)} "
                     f"| {fmt(st['p95_abs'], unit)} | {st['med_pct']:.2f}% | {st['verdict']} |")

    # температуры — отдельным блоком с нормализацией chip
    try:
        names = {s["metric"]["chip"]: s["metric"]["chip_name"] for s in q_instant("node_hwmon_chip_names")}
        rb_q = q_range("node_hwmon_temp_celsius", start, end, step)
        Bt = {}
        for s in rb_q:
            key = (names.get(s["metric"]["chip"], s["metric"]["chip"]), s["metric"]["sensor"])
            Bt.setdefault(key, {float(t): float(v) for t, v in s["values"]})
        At = {}
        for s in q_range("zoporter_temperature_celsius", start, end, step):
            At.setdefault((s["metric"]["chip"], s["metric"]["input"]), {float(t): float(v) for t, v in s["values"]})
        for (chip, inp), ad in sorted(At.items()):
            # ищем пару node: совпадение chip_name и ближайший sensor
            cand = [k for k in Bt if k[0] == chip]
            if not cand: continue
            key = (chip, inp) if (chip, inp) in Bt else cand[0]
            bd = Bt[key]
            common = set(ad) & set(bd)
            diffs = sorted(abs(ad[t] - bd[t]) for t in common)
            if not diffs: continue
            lines.append(f"| Температура {chip}/{inp} ↔ {key[0]}/{key[1]} | 1 | {len(diffs)} "
                         f"| {fmt(diffs[len(diffs)//2], 'celsius')} | {fmt(diffs[int(len(diffs)*0.95)], 'celsius')} "
                         f"| — | {'✅ точное' if diffs[len(diffs)//2] <= 2.5 else '🟡 расходится'} |")
            ok += diffs[len(diffs)//2] < 0.5
    except Exception as e:
        lines.append(f"| Температура | — | — | — | — | — | ⚪ ошибка: {str(e)[:60]} |")
        skipped += 1

    # себестоимость
    lines.append("")
    lines.append("## Себестоимость экспортёров")
    z = zoporter_self()
    try:
        ncpu = q_instant(f"100 * rate(process_cpu_seconds_total{{job=\"node-exporter\"}}[{secs}s])")[0]["value"][1]
        nrss = q_instant('process_resident_memory_bytes{job="node-exporter"}')[0]["value"][1]
    except Exception:
        ncpu = nrss = None
    if z:
        try:
            bsz = f", бинарь {os.path.getsize(z['exe'])/1024:.0f} КиБ ({os.path.basename(z['exe'])})"
        except OSError:
            bsz = ""
        lines.append(f"- **zoporter** (pid {z['pid']}): CPU {z['cpu_pct']:.2f}% ядра, "
                     f"RSS {z['rss']/2**20:.1f} MiB{bsz}")
    if ncpu is not None:
        lines.append(f"- **node_exporter**: CPU {float(ncpu):.2f}% ядра, RSS {float(nrss)/2**20:.1f} MiB, контейнер ~60 MiB image")
        if z:
            cr, zn = float(ncpu) or 1e-9, max(z["cpu_pct"], 1e-9)
            lines.append(f"- **итог**: zoporter легче по CPU ×{cr/zn:.0f}, по RSS ×{float(nrss)/z['rss']:.0f}")
    lines.append("")
    lines.append(f"**Резюме:** ✅ точных: {ok}, 🟢/🟡 близких: {warn}, 🔴 расхождений: {bad}, ⚪ без данных: {skipped}")

    report = "\n".join(lines) + "\n"
    out = os.path.join(os.path.dirname(os.path.realpath(__file__)), "..", "compare-report.md")
    with open(out, "w", encoding="utf-8") as f:
        f.write(report)
    print(report)
    print(f"[записан {os.path.realpath(out)}]", file=sys.stderr)

if __name__ == "__main__":
    main()
