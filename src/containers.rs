// Метрики контейнеров из cgroup v2 — без docker socket, без kubelet API.
// Читаем напрямую cpu.stat / memory.current / memory.stat / pressure / io.stat
// у cgroup'ов контейнеров (docker|containerd|cri-o, systemd или cgroupfs driver)
// и вытаскиваем pod_uid/qos/namespace/name из имён kubepods-срезов.
// Имена подов по systemd-драйверу содержат только UID — точные имена даёт
// kubelet/kube-state-metrics, здесь мы даём идентификатор + метрики.
//
// v0.5.0: причина тишины видна в zoporter_container_collector_enabled
// (mode=v2 работает / v1 не поддерживается / none нет иерархии), а не молчанием.
// Память: usage = memory.current, rss = anon из memory.stat — имена повторяют
// container_memory_usage_bytes / container_memory_rss у cAdvisor.

use crate::util::{esc, list_dir, metric, mtype, read_str, Ctx};

fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Контейнерный cgroup: docker-<hex64>.scope, cri-containerd-<hex64>.scope,
/// cri-o-<hex64>.scope, cri-crio-<hex64>.scope или просто <hex64> (cgroupfs).
fn container_of(name: &str) -> Option<(&'static str, &str)> {
    fn hex(s: &str) -> Option<&str> {
        let h = s.strip_suffix(".scope").unwrap_or(s);
        if is_hex(h, 64) {
            Some(&h[..12])
        } else {
            None
        }
    }
    if let Some(rest) = name.strip_prefix("docker-") {
        return hex(rest).map(|id| ("docker", id));
    }
    for (pre, kind) in [
        ("cri-containerd-", "containerd"),
        ("cri-crio-", "crio"),
        ("cri-o-", "crio"),
    ] {
        if let Some(rest) = name.strip_prefix(pre) {
            return hex(rest).map(|id| (kind, id));
        }
    }
    if is_hex(name, 64) {
        return Some(("runtime", &name[..12]));
    }
    None
}

/// kubepods-<qos>-pod<uid>[_name_<pod>_namespace_<ns>].slice -> (qos, uid, pod, ns)
fn pod_of(name: &str) -> Option<(String, String, String, String)> {
    let core = name.strip_prefix("kubepods-")?.strip_suffix(".slice")?;
    let (qos, tail) = if let Some(i) = core.find("-pod") {
        (core[..i].to_string(), &core[i + 4..])
    } else if core.starts_with("pod") && core.len() > 3 {
        (String::new(), &core[3..]) // cgroupfs: guaranteed-поды висят прямо в kubepods
    } else {
        return None;
    };
    if tail == "burstable" || tail == "guaranteed" || tail == "besteffort" || tail.is_empty() {
        return None; // сам срез QoS, не под
    }
    // legacy cgroupfs-драйвер: <uid>_name_<pod>_namespace_<ns>
    if let Some(pos) = tail.find("_name_") {
        let uid = tail[..pos].replace('_', "-");
        let rest = &tail[pos + 6..];
        let (pod, ns) = match rest.find("_namespace_") {
            Some(i) => (rest[..i].to_string(), rest[i + 11..].to_string()),
            None => (rest.to_string(), String::new()),
        };
        return Some((qos, uid, pod, ns));
    }
    let uid = tail.replace('_', "-");
    Some((qos, uid, String::new(), String::new()))
}

struct PodCtx {
    qos: String,
    uid: String,
    pod: String,
    ns: String,
}

/// Значение по ключу из файлов вида cpu.stat / memory.stat («key value», построчно).
fn stat_key(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else {
            continue;
        };
        if k == key {
            return v.parse().ok();
        }
    }
    None
}

/// some avg10=0.15 avg60=... total=... -> 0.15
fn pressure_avg10(text: &str) -> Option<f64> {
    let some = text.lines().find(|l| l.starts_with("some"))?;
    some.split_whitespace()
        .nth(1)?
        .strip_prefix("avg10=")?
        .parse()
        .ok()
}

fn pressure(dir: &str, file: &str) -> Option<f64> {
    pressure_avg10(&read_str(&format!("{dir}/{file}"))?)
}

/// io.stat: «N:M rbytes=.. wbytes=..» по всем дискам -> (r, w).
fn io_totals(text: &str) -> (u64, u64) {
    let (mut r, mut w) = (0u64, 0u64);
    for line in text.lines() {
        for kv in line.split_whitespace() {
            if let Some(v) = kv.strip_prefix("rbytes=") {
                r += v.parse().unwrap_or(0);
            } else if let Some(v) = kv.strip_prefix("wbytes=") {
                w += v.parse().unwrap_or(0);
            }
        }
    }
    (r, w)
}

fn emit_leaf(path: &str, kind: &str, id: &str, p: &Option<PodCtx>, ctx: &Ctx, out: &mut String) {
    let pod = |k: &PodCtx| {
        format!(
            ",qos=\"{}\",pod_uid=\"{}\",pod=\"{}\",namespace=\"{}\"",
            esc(&k.qos),
            esc(&k.uid),
            esc(&k.pod),
            esc(&k.ns)
        )
    };
    let lbl = match p {
        Some(k) => format!("kind=\"{kind}\",id=\"{id}\"{}", pod(k)),
        None => format!("kind=\"{kind}\",id=\"{id}\""),
    };

    if let Some(cpu) = read_str(&format!("{path}/cpu.stat")) {
        if let Some(us) = stat_key(&cpu, "usage_usec") {
            metric(
                out,
                ctx,
                "zoporter_container_cpu_seconds_total",
                &lbl,
                us as f64 / 1e6,
            );
        }
        // throttled_usec > 0 значит cgroup упирался в CFS-квоту (лимит CPU) —
        // ровно то, для чего у cAdvisor есть container_cpu_cfs_throttled_*
        if let Some(us) = stat_key(&cpu, "throttled_usec") {
            if us > 0 {
                metric(
                    out,
                    ctx,
                    "zoporter_container_cpu_throttled_seconds_total",
                    &lbl,
                    us as f64 / 1e6,
                );
            }
        }
        if let Some(n) = stat_key(&cpu, "nr_throttled") {
            if n > 0 {
                metric(
                    out,
                    ctx,
                    "zoporter_container_cpu_throttled_periods_total",
                    &lbl,
                    n as f64,
                );
            }
        }
    }
    // usage — вся текущая память cgroup (memory.current), rss — только анонимная
    // (anon из memory.stat). Те же смыслы, что у cAdvisor.
    if let Some(m) = read_u64_at(&format!("{path}/memory.current")) {
        metric(
            out,
            ctx,
            "zoporter_container_memory_usage_bytes",
            &lbl,
            m as f64,
        );
    }
    if let Some(st) = read_str(&format!("{path}/memory.stat")) {
        if let Some(anon) = stat_key(&st, "anon") {
            metric(
                out,
                ctx,
                "zoporter_container_memory_rss_bytes",
                &lbl,
                anon as f64,
            );
        }
    }
    if let Some(pr) = read_u64_at(&format!("{path}/pids.current")) {
        metric(out, ctx, "zoporter_container_processes", &lbl, pr as f64);
    }
    if let Some(v) = pressure(path, "cpu.pressure") {
        metric(
            out,
            ctx,
            "zoporter_container_psi_some_avg10",
            &format!("{lbl},resource=\"cpu\""),
            v,
        );
    }
    if let Some(v) = pressure(path, "memory.pressure") {
        metric(
            out,
            ctx,
            "zoporter_container_psi_some_avg10",
            &format!("{lbl},resource=\"memory\""),
            v,
        );
    }
    if let Some(v) = pressure(path, "io.pressure") {
        metric(
            out,
            ctx,
            "zoporter_container_psi_some_avg10",
            &format!("{lbl},resource=\"io\""),
            v,
        );
    }
    // «под убили OOM-killer'ом» — главный алерт диагности к8s-парка
    if let Some(ev) = read_str(&format!("{path}/memory.events")) {
        if let Some(n) = stat_key(&ev, "oom_kill") {
            if n > 0 {
                metric(
                    out,
                    ctx,
                    "zoporter_container_oom_events_total",
                    &lbl,
                    n as f64,
                );
            }
        }
    }
    if let Some(io) = read_str(&format!("{path}/io.stat")) {
        let (r, w) = io_totals(&io);
        metric(
            out,
            ctx,
            "zoporter_container_io_bytes_total",
            &format!("{lbl},direction=\"r\""),
            r as f64,
        );
        metric(
            out,
            ctx,
            "zoporter_container_io_bytes_total",
            &format!("{lbl},direction=\"w\""),
            w as f64,
        );
    }
}

fn read_u64_at(path: &str) -> Option<u64> {
    read_str(path)?.trim().parse().ok()
}

// dir — «виртуальный» путь вида /sys/fs/cgroup/...: все чтения идут через util
// (он сам навешивает --path-rootfs), никаких прямых fs:: вызовов здесь быть не должно.
fn walk(dir: &str, depth: u8, p: &Option<PodCtx>, out: &mut String, ctx: &Ctx, n: &mut usize) {
    if depth > 5 || *n > 4096 {
        return;
    }
    for name in list_dir(dir) {
        let full = format!("{dir}/{name}");
        if let Some((kind, id)) = container_of(&name) {
            emit_leaf(&full, kind, id, p, ctx, out);
            *n += 1;
            continue;
        }
        if let Some((qos, uid, pod, ns)) = pod_of(&name) {
            // сам срез пода — это тоже cgroup: отдаём агрегат пода
            let cur = Some(PodCtx { qos, uid, pod, ns });
            emit_leaf(&full, "pod", "", &cur, ctx, out);
            *n += 1;
            walk(&full, depth + 1, &cur, out, ctx, n);
            continue;
        }
        // служебные каталоги с дочерними cgroup'ами (включая kubepods-<qos>.slice)
        if [
            "system.slice",
            "docker",
            "kubepods",
            "user.slice",
            "cri-containerd.slice",
        ]
        .contains(&name.as_str())
            || (name.starts_with("kubepods") && name.ends_with(".slice"))
        {
            walk(&full, depth + 1, &None, out, ctx, n);
        }
    }
}

/// Точка входа. Причина отсутствия метрик — в collector_enabled{mode}.
/// false возвращает только когда /sys/fs/cgroup пуст (сломанное окружение);
/// cgroup v1 — штатная неподдерживаемая конфигурация, считать её «сбоем сбора»
/// значит топить collect_failures_total на нормальных хостах.
pub fn collect(ctx: &Ctx, out: &mut String) -> bool {
    let root = "/sys/fs/cgroup";
    let mode = if read_str(&format!("{root}/cgroup.controllers")).is_some() {
        "v2"
    } else if list_dir(root).is_empty() {
        "none"
    } else {
        "v1" // v1: подкаталоги по контроллерам, но нет cgroup.controllers
    };
    mtype(out, "zoporter_container_collector_enabled", "gauge");
    metric(
        out,
        ctx,
        "zoporter_container_collector_enabled",
        &format!("mode=\"{mode}\""),
        1.0,
    );
    if mode != "v2" {
        return mode != "none";
    }
    let mut n = 0usize;
    let body = {
        let mut buf = String::new();
        walk(root, 0, &None, &mut buf, ctx, &mut n);
        buf
    };
    if body.is_empty() {
        return true; // v2 есть, контейнеров нет — не позоримся TYPE без серий
    }
    // TYPE — только для семейств, которые реально дали серии (io.stat/PSI/
    // throttled/oom могут отсутствовать). throttled и oom отдаём только при
    // ненулевых значениях: отсутствие серии = 0, кардинальность не раздуваем.
    for (name, kind) in [
        ("zoporter_container_cpu_seconds_total", "counter"),
        ("zoporter_container_io_bytes_total", "counter"),
        ("zoporter_container_cpu_throttled_seconds_total", "counter"),
        ("zoporter_container_cpu_throttled_periods_total", "counter"),
        ("zoporter_container_oom_events_total", "counter"),
        ("zoporter_container_memory_usage_bytes", "gauge"),
        ("zoporter_container_memory_rss_bytes", "gauge"),
        ("zoporter_container_processes", "gauge"),
        ("zoporter_container_psi_some_avg10", "gauge"),
    ] {
        if body.contains(&format!("{name}{{")) {
            mtype(out, name, kind);
        }
    }
    out.push_str(&body);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const H64: &str = "4dc3a97c5f1e0d2b6a8f9c3e5d7b1a2c4e6f8a0b1c2d3e4f5a6b7c8d9e0f1a2b";

    #[test]
    fn container_kinds() {
        assert_eq!(
            container_of(&format!("docker-{H64}.scope")),
            Some(("docker", &H64[..12]))
        );
        assert_eq!(
            container_of(&format!("cri-containerd-{H64}.scope")),
            Some(("containerd", &H64[..12]))
        );
        assert_eq!(
            container_of(&format!("cri-o-{H64}.scope")),
            Some(("crio", &H64[..12]))
        );
        assert_eq!(
            container_of(&format!("cri-crio-{H64}.scope")),
            Some(("crio", &H64[..12]))
        );
        assert_eq!(container_of(H64), Some(("runtime", &H64[..12])));
        assert_eq!(container_of("init.scope"), None);
        assert_eq!(container_of("system.slice"), None);
        assert_eq!(container_of("docker-abc.scope"), None); // короткий hex
        assert_eq!(
            container_of(&format!("cri-containerd-{}zz.scope", &H64[..62])),
            None
        ); // не hex
    }

    #[test]
    fn pod_names() {
        // systemd-драйвер: uid с подчёркиваниями вместо дефисов
        let uid = "8e3b5f14-2d0c-4c3f-9d2e-1f6a7b8c9d0e".replace('-', "_");
        let n = format!("kubepods-besteffort-pod{uid}.slice");
        let (q, u, pod, ns) = pod_of(&n).unwrap();
        assert_eq!(q, "besteffort");
        assert_eq!(u, "8e3b5f14-2d0c-4c3f-9d2e-1f6a7b8c9d0e");
        assert!(pod.is_empty() && ns.is_empty());

        // legacy cgroupfs: имя пода и namespace зашиты в срез
        let n2 = "kubepods-besteffort-pod8e3b5f14_2d0c_4c3f_9d2e_1f6a7b8c9d0e_name_redis_namespace_default.slice";
        let (q, u, pod, ns) = pod_of(n2).unwrap();
        assert_eq!(q, "besteffort");
        assert_eq!(u, "8e3b5f14-2d0c-4c3f-9d2e-1f6a7b8c9d0e");
        assert_eq!(pod, "redis");
        assert_eq!(ns, "default");

        // guaranteed в cgroupfs — без qos-среза
        let n3 = "kubepods-pod8e3b5f14_2d0c_4c3f_9d2e_1f6a7b8c9d0e.slice";
        let (q, u, ..) = pod_of(n3).unwrap();
        assert_eq!(q, "");
        assert_eq!(u, "8e3b5f14-2d0c-4c3f-9d2e-1f6a7b8c9d0e");

        // срезы QoS и чужие имена — не под
        assert!(pod_of("kubepods-burstable.slice").is_none());
        assert!(pod_of("kubepods.slice").is_none());
        assert!(pod_of("docker.scope").is_none());
        assert!(pod_of("kubepods-pod.slice").is_none());
    }

    #[test]
    fn parsers() {
        assert_eq!(
            stat_key("usage_usec 1234567\nuser_usec 100", "usage_usec"),
            Some(1234567)
        );
        assert_eq!(stat_key("anon 4096\nfile 2048", "anon"), Some(4096));
        assert_eq!(stat_key("anon 4096\nfile 2048", "file"), Some(2048));
        assert_eq!(stat_key("anon 4096", "slab"), None);
        assert_eq!(stat_key("\nanon bad\n", "anon"), None); // не число
        assert_eq!(stat_key("", "anon"), None);

        assert_eq!(
            pressure_avg10(
                "some avg10=0.15 avg60=1.20 avg300=3.40 total=999\nfull avg10=0.00 total=0"
            ),
            Some(0.15)
        );
        assert_eq!(
            pressure_avg10("full avg10=0.5 total=1\nsome avg10=0.00 total=0"),
            Some(0.0)
        );
        assert_eq!(pressure_avg10("full avg10=0.5 total=1"), None);
        assert_eq!(pressure_avg10("some garbage\n"), None);

        let (r, w) = io_totals(
            "0:16 rbytes=1000 wbytes=2000 rios=1 wios=2\n8:0 rbytes=5 wbytes=0 rios=1 wios=0",
        );
        assert_eq!((r, w), (1005, 2000));
        assert_eq!(io_totals("мусор"), (0, 0));
    }
}
