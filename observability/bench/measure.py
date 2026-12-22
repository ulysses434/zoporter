#!/usr/bin/env python3
"""measure.py — себестоимость агентов мониторинга по данным cAdvisor.

Один наблюдатель (cAdvisor) меряет все контейнеры одинаково: CPU % ядра и RSS.
Окно: последние N минут, шаг 10 с. плюс coverage-проверки живых эндпоинтов.
"""
import json, re, subprocess, sys, time, urllib.request

VM = "http://127.0.0.1:8428"
NAMES = {
    "zt-zoporter": "zoporter 0.3.0 (наш)",
    "zt-node-exporter": "node_exporter 1.8.2",
    "zt-bench-netdata": "netdata",
    "zt-bench-telegraf": "telegraf",
    "zt-bench-glances": "glances",
    "zt-bench-beszel-agent": "beszel-agent",
    "zt-bench-beszel-hub": "beszel-hub (сервер!)",
    "zt-cadvisor": "cAdvisor (наблюдатель)",
}

def q(expr):
    url = VM + "/api/v1/query?" + urllib.parse.urlencode({"query": expr})
    return json.load(urllib.request.urlopen(url))["data"]["result"]

import urllib.parse

def main():
    win = sys.argv[1] if len(sys.argv) > 1 else "8m"
    rows = []
    names_re = "|".join(NAMES)
    cpu = {s["metric"]["name"]: float(s["value"][1]) for s in
           q(f'100 * sum by(name)(rate(container_cpu_usage_seconds_total{{name=~"{names_re}",id!="/"}}[{win}]))')}
    rss = {s["metric"]["name"]: float(s["value"][1]) for s in
           q(f'max by(name)(container_memory_rss{{name=~"{names_re}",id!="/"}})')}
    ws = {s["metric"]["name"]: float(s["value"][1]) for s in
          q(f'max by(name)(container_memory_working_set_bytes{{name=~"{names_re}",id!="/"}})')}
    print(f"{'агент':28} {'CPU, % ядра':>12} {'RSS, MiB':>10} {'WorkSet, MiB':>13}")
    for n, label in NAMES.items():
        if n in cpu or n in rss:
            rows.append((cpu.get(n, 0), rss.get(n, 0), ws.get(n, 0), label))
    for c, r, w, label in sorted(rows):
        print(f"{label:28} {c:12.2f} {r/2**20:10.1f} {w/2**20:13.1f}")

    # coverage: живые эндпоинты
    print("\n--- coverage (живые проверки) ---")
    def curl(url, user=None):
        try:
            req = urllib.request.Request(url)
            if user:
                import base64
                req.add_header("Authorization", "Basic " + base64.b64encode(user.encode()).decode())
            return urllib.request.urlopen(req, timeout=5).read().decode(errors="ignore")
        except Exception as e:
            return f"ERR {e}"
    nd = curl("http://127.0.0.1:19999/api/v1/charts")
    try:
        charts = set(json.loads(nd)["charts"].keys())
        def has(*subs): return "✅" if any(any(s in c for s in subs) for c in charts) else "—"
        print(f"netdata: cpu={has('system.cpu')} load={has('system.load')} mem={has('system.ram')} "
              f"disk_io(await)={has('disk.ops','disk.io')} fs={has('system.filesystem','disk_space')} "
              f"net={has('system.net','net.')} temp={has('sensors.temp')} cpufreq={has('cpu_scaling','cpufreq')} "
              f"procs={has('system.processes','services')}")
    except Exception:
        print("netdata: charts не получены:", nd[:60])
    pl = curl("http://127.0.0.1:61208/api/5/pluginslist")
    try:
        plugins = set(json.loads(pl))
        need = {"cpu","load","mem","fs","diskio","network","sensors","processcount","uptime"}
        print("glances v5: плагины:", ",".join(sorted(plugins & need)), "| нет prometheus-эндпоинта (pull JSON REST)")
        print("glances: temp =", "✅" if "sensors" in plugins else "—")
    except Exception:
        print("glances: REST недоступен:", pl[:60])
    tg = subprocess.run(["docker", "logs", "--since", "5m", "zt-bench-telegraf"],
                        capture_output=True, text=True).stdout
    meas = set(re.findall(r"^([a-z_]+),", tg, re.M))
    print("telegraf: measurements:", ",".join(sorted(meas))[:200])
    print("telegraf: temp =", "✅" if "temp," in tg else "—")

    # beszel: последнее сообщение системы
    try:
        r = subprocess.run(["sh", "-c",
            'UTOK=$(curl -s -X POST http://127.0.0.1:8090/api/collections/users/auth-with-password '
            '-H "Content-Type: application/json" -d \'{"identity":"bench@bench.local","password":"benchpass12345"}\' '
            '| python3 -c "import json,sys;print(json.load(sys.stdin).get(\'token\',\'\'))"); '
            'curl -s -H "Authorization: $UTOK" http://127.0.0.1:8090/api/collections/systems/records'],
            capture_output=True, text=True).stdout
        items = json.loads(r)["items"]
        print("beszel: поля системы:", sorted((items[0].get("info") or {}).keys()) if items else "нет")
    except Exception as e:
        print("beszel:", e)

if __name__ == "__main__":
    main()
