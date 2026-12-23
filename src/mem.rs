use crate::util::{metric, mtype, read_str, Ctx};

static WANTED: [(&str, &str); 12] = [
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

/// Строка /proc/meminfo -> (kind, байты). Неинтересные ключи -> None.
fn parse_meminfo_line(line: &str) -> Option<(&'static str, f64)> {
    let (k, rest) = line.split_once(':')?;
    let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
    let (_, kind) = WANTED.iter().find(|(n, _)| *n == k)?;
    Some((kind, kb as f64 * 1024.0))
}

pub fn collect(ctx: &Ctx, out: &mut String) -> bool {
    let Some(f) = read_str("/proc/meminfo") else {
        return false;
    };
    mtype(out, "zoporter_memory_bytes", "gauge");
    for line in f.lines() {
        if let Some((kind, bytes)) = parse_meminfo_line(line) {
            metric(
                out,
                ctx,
                "zoporter_memory_bytes",
                &format!("kind=\"{kind}\""),
                bytes,
            );
        }
    }
    true
}

/// Замена PSI без PSI: прямые индикаторы stalls из /proc/vmstat.
/// pgscan_direct — процессы встали на прямой reclaim; compact_stall —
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
                metric(
                    out,
                    ctx,
                    "zoporter_vmstat_total",
                    &format!("field=\"{k}\""),
                    v,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_lines() {
        assert_eq!(
            parse_meminfo_line("MemTotal:       16311264 kB"),
            Some(("total", 16311264.0 * 1024.0))
        );
        assert_eq!(
            parse_meminfo_line("SwapFree:  0 kB"),
            Some(("swap_free", 0.0))
        );
        assert_eq!(
            parse_meminfo_line("AnonPages:    987654 kB"),
            Some(("anon", 987654.0 * 1024.0))
        );
        assert_eq!(parse_meminfo_line("HugePages_Total:       0"), None); // нет в WANTED
        assert_eq!(parse_meminfo_line("DupText:  7 kB"), None);
        assert_eq!(parse_meminfo_line("MemTotal: notanumber kB"), None);
        assert_eq!(parse_meminfo_line("мусорная строка"), None);
    }
}
