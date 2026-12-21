use crate::util::{metric, mtype, read_str, Ctx};

const MODES: [&str; 8] = [
    "user", "nice", "system", "idle", "iowait", "irq", "softirq", "steal",
];
/// USER_HZ фиксирован в Linux (100) на всех целевых архитектурах, кроме alpha
const USER_HZ: f64 = 100.0;

pub struct Cpu {
    prev: Vec<[u64; 8]>,
    first: bool,
    pub procs_running: u64,
    pub procs_blocked: u64,
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            prev: Vec::new(),
            first: true,
            procs_running: 0,
            procs_blocked: 0,
        }
    }

    pub fn collect(&mut self, ctx: &Ctx, dt: Option<f64>, out: &mut String) -> bool {
        let Some(stat) = read_str("/proc/stat") else {
            return false;
        };
        let mut cur: Vec<[u64; 8]> = Vec::with_capacity(16);
        for line in stat.lines() {
            let b = line.as_bytes();
            if b.starts_with(b"cpu") && b.len() > 3 && b[3].is_ascii_digit() {
                let mut a = [0u64; 8];
                for (i, tok) in line.split_whitespace().skip(1).take(8).enumerate() {
                    a[i] = tok.parse::<u64>().unwrap_or(0);
                }
                cur.push(a);
            } else if let Some(v) = line.strip_prefix("procs_running ") {
                self.procs_running = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("procs_blocked ") {
                self.procs_blocked = v.trim().parse().unwrap_or(0);
            }
        }

        // Сырые счётчики — стандартный совместимый слой
        mtype(out, "zoporter_cpu_seconds_total", "counter");
        for (i, m) in cur.iter().enumerate() {
            for (j, mode) in MODES.iter().enumerate() {
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_seconds_total",
                    &format!("cpu=\"{i}\",mode=\"{mode}\""),
                    m[j] as f64 / USER_HZ,
                );
            }
        }

        // Производные за последний тик — вот она, точность 1 секунды
        let prev = std::mem::replace(&mut self.prev, Vec::new());
        if !self.first {
            if let Some(d) = dt {
                if d > 0.0 && !prev.is_empty() {
                    mtype(out, "zoporter_cpu_usage_pct", "gauge");
                    mtype(out, "zoporter_cpu_iowait_pct", "gauge");
                    mtype(out, "zoporter_cpu_steal_pct", "gauge");
                    for (i, m) in cur.iter().enumerate() {
                        let Some(p) = prev.get(i) else { continue };
                        let deltas: [u64; 8] =
                            std::array::from_fn(|k| m[k].saturating_sub(p[k]));
                        let total: f64 =
                            deltas.iter().map(|x| *x as f64).sum::<f64>() / USER_HZ;
                        let idle = (deltas[3] + deltas[4]) as f64 / USER_HZ;
                        let busy = (total - idle).max(0.0);
                        let lbl = format!("cpu=\"{i}\"");
                        metric(
                            out,
                            ctx,
                            "zoporter_cpu_usage_pct",
                            &lbl,
                            100.0 * busy / d,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_cpu_iowait_pct",
                            &lbl,
                            100.0 * (deltas[4] as f64 / USER_HZ) / d,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_cpu_steal_pct",
                            &lbl,
                            100.0 * (deltas[7] as f64 / USER_HZ) / d,
                        );
                    }
                }
            }
        }
        self.prev = cur;
        self.first = false;
        true
    }
}

/// Экспериментальный сырой счётчик наносекундной загрузки из /proc/schedstat
/// (формат "cpuN + 9 полей", поля 6/7 = cpu_busy/cpu_idlet, ядра 5.14+).
/// Семантику полей проверяем на живых машинах; в derived-метрики не подмешивается.
pub fn collect_schedstat(ctx: &Ctx, out: &mut String) {
    let Some(f) = read_str("/proc/schedstat") else {
        return;
    };
    let mut rows: Vec<(u64, u64)> = Vec::new();
    for line in f.lines() {
        if !line.starts_with("cpu") {
            continue;
        }
        let t: Vec<&str> = line.split_whitespace().collect();
        if t.len() != 10 {
            return; // неизвестный формат — не гадаем
        }
        let (Ok(b), Ok(i)) = (t[7].parse::<u64>(), t[8].parse::<u64>()) else {
            return;
        };
        rows.push((b, i));
    }
    if rows.is_empty() {
        return;
    }
    mtype(out, "zoporter_cpu_sched_busy_seconds_total", "counter");
    mtype(out, "zoporter_cpu_sched_idle_seconds_total", "counter");
    for (i, (b, idl)) in rows.iter().enumerate() {
        metric(
            out,
            ctx,
            "zoporter_cpu_sched_busy_seconds_total",
            &format!("cpu=\"{i}\""),
            *b as f64 / 1e9,
        );
        metric(
            out,
            ctx,
            "zoporter_cpu_sched_idle_seconds_total",
            &format!("cpu=\"{i}\""),
            *idl as f64 / 1e9,
        );
    }
}
