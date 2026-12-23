// Метрики контейнеров из cgroup v2 — без docker socket, без kubelet API.
// Читаем напрямую cpu.stat / memory.current / pressure / io.stat у cgroup'ов
// контейнеров (docker|containerd|cri-o, systemd или cgroupfs driver) и
// вытаскиваем pod_uid/qos/namespace/name из имён kubepods-срезов.
// Имена подов по systemd-драйверу содержат только UID — точные имена даёт
// kubelet/kube-state-metrics, здесь мы даём идентификатор + метрики.

use crate::util::{esc, list_dir, metric, mtype, read_str, Ctx};

fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Контейнерный cgroup: docker-<hex64>.scope, cri-containerd-<hex64>.scope,
/// cri-o-<hex64>.scope, cri-crio-<hex64>.scope или просто <hex64> (cgroupfs).
fn container_of(name: &str) -> Option<(&'static str, &str)> {
    fn hex(s: &str) -> Option<&str> {
        let h = s.strip_suffix(".scope").unwrap_or(s);
        if is_hex(h, 64) { Some(&h[..12]) } else { None }
    }
    if let Some(rest) = name.strip_prefix("docker-") {
        return hex(rest).map(|id| ("docker", id));
    }
    for (pre, kind) in [("cri-containerd-", "containerd"), ("cri-crio-", "crio"), ("cri-o-", "crio")] {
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
    let (qos, tail) = match core.find("-pod") {
        Some(i) => (core[..i].to_string(), &core[i + 4..]),
        None => return None,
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

fn pressure(dir: &str, file: &str) -> Option<f64> {
    // some avg10=0.15 avg60=... ; full ...
    let s = read_str(&format!("{dir}/{file}"))?;
    let some = s.lines().find(|l| l.starts_with("some"))?;
    let kv = some.split_whitespace().nth(1)?;
    kv.strip_prefix("avg10=")?.parse().ok()
}

fn emit_leaf(path: &str, kind: &str, id: &str, p: &Option<PodCtx>, ctx: &Ctx, out: &mut String) {
    let pod = |k: &PodCtx| format!(",qos=\"{}\",pod_uid=\"{}\",pod=\"{}\",namespace=\"{}\"", esc(&k.qos), esc(&k.uid), esc(&k.pod), esc(&k.ns));
    let lbl = match p {
        Some(k) => format!("kind=\"{kind}\",id=\"{id}\"{}", pod(k)),
        None => format!("kind=\"{kind}\",id=\"{id}\""),
    };

    if let Some(cpu) = read_str(&format!("{path}/cpu.stat")) {
        if let Some(l) = cpu.lines().find(|l| l.starts_with("usage_usec")) {
            if let Some(us) = l.split_whitespace().nth(1).and_then(|t| t.parse::<f64>().ok()) {
                metric(out, ctx, "zoporter_container_cpu_seconds_total", &lbl, us / 1e6);
            }
        }
    }
    if let Some(m) = read_u64_at(&format!("{path}/memory.current")) {
        metric(out, ctx, "zoporter_container_memory_bytes", &lbl, m as f64);
    }
    if let Some(pr) = read_u64_at(&format!("{path}/pids.current")) {
        metric(out, ctx, "zoporter_container_processes", &lbl, pr as f64);
    }
    if let Some(v) = pressure(path, "cpu.pressure") {
        metric(out, ctx, "zoporter_container_psi_some_avg10", &format!("{lbl},resource=\"cpu\""), v);
    }
    if let Some(v) = pressure(path, "memory.pressure") {
        metric(out, ctx, "zoporter_container_psi_some_avg10", &format!("{lbl},resource=\"memory\""), v);
    }
    if let Some(io) = read_str(&format!("{path}/io.stat")) {
        let (mut r, mut w) = (0u64, 0u64);
        for line in io.lines() {
            for kv in line.split_whitespace() {
                if let Some(v) = kv.strip_prefix("rbytes=") {
                    r += v.parse().unwrap_or(0);
                } else if let Some(v) = kv.strip_prefix("wbytes=") {
                    w += v.parse().unwrap_or(0);
                }
            }
        }
        metric(out, ctx, "zoporter_container_io_bytes_total", &format!("{lbl},direction=\"r\""), r as f64);
        metric(out, ctx, "zoporter_container_io_bytes_total", &format!("{lbl},direction=\"w\""), w as f64);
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
        if ["system.slice", "docker", "kubepods", "user.slice", "cri-containerd.slice"].contains(&name.as_str())
            || (name.starts_with("kubepods") && name.ends_with(".slice"))
        {
            walk(&full, depth + 1, &None, out, ctx, n);
        }
    }
}

/// Точка входа: есть ли cgroup v2 и что нашли.
pub fn collect(ctx: &Ctx, out: &mut String) -> bool {
    let root = "/sys/fs/cgroup";
    if read_str(&format!("{root}/cgroup.controllers")).is_none() {
        return false; // v1 — молчим (иначе враньё по половине полей)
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
    mtype(out, "zoporter_container_cpu_seconds_total", "counter");
    mtype(out, "zoporter_container_io_bytes_total", "counter");
    for name in [
        "zoporter_container_memory_bytes",
        "zoporter_container_processes",
        "zoporter_container_psi_some_avg10",
    ] {
        mtype(out, name, "gauge");
    }
    out.push_str(&body);
    true
}
