use crate::util::{metric, mtype, read_str, Ctx};

const WANTED: [(&str, &str); 12] = [
    ("MemTotal", "total"),
    ("MemFree", "free"),
    ("MemAvailable", "available"),
    ("Buffers", "buffers"),
    ("Cached", "cached"),
    ("Shmem", "shmem"),
    ("SReclaimable", "reclaimable"),
    ("Dirty", "dirty"),
    ("Writeback", "writeback"),
    ("AnonPages", "anon"),
    ("SwapTotal", "swap_total"),
    ("SwapFree", "swap_free"),
];

pub fn collect(ctx: &Ctx, out: &mut String) -> bool {
    let Some(f) = read_str("/proc/meminfo") else {
        return false;
    };
    mtype(out, "zoporter_memory_bytes", "gauge");
    for line in f.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(kb) = rest
            .trim()
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<u64>().ok())
        else {
            continue;
        };
        if let Some((_, kind)) = WANTED.iter().find(|(n, _)| *n == k) {
            metric(
                out,
                ctx,
                "zoporter_memory_bytes",
                &format!("kind=\"{kind}\""),
                kb as f64 * 1024.0,
            );
        }
    }
    true
}

/// Замена PSI без PSI: прямые индикаторы stalls из /proc/vmstat.
/// pgscan_direct — процессы встали на прямую ре克莱йм-сборку; compact_stall —
/// встали на компакцию; pswp* — своп затарабанил.
const VM_WANTED: [&str; 11] = [
    "pswpin",
    "pswpout",
    "pgscan_direct",
    "pgscan_direct_throttle",
    "pgscan_kswapd",
    "pgsteal_direct",
    "pgsteal_kswapd",
    "compact_stall",
    "allocstall_normal",
    "allocstall_movable",
    "oom_kill",
];

pub fn vmstat(ctx: &Ctx, out: &mut String) {
    let Some(f) = read_str("/proc/vmstat") else {
        return;
    };
    mtype(out, "zoporter_vmstat_total", "counter");
    for line in f.lines() {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else {
            continue;
        };
        if VM_WANTED.contains(&k) {
            if let Ok(v) = v.parse::<f64>() {
                metric(out, ctx, "zoporter_vmstat_total", &format!("field=\"{k}\""), v);
            }
        }
    }
}
