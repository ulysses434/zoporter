use crate::cpu::Cpu;
use crate::util::{metric, mtype, read_str, Ctx};

pub struct Load {
    ewma: [Option<f64>; 3],
    taus: [f64; 3],
    win: [&'static str; 3],
}

impl Load {
    pub fn new() -> Self {
        Load {
            ewma: [None, None, None],
            taus: [10.0, 30.0, 60.0],
            win: ["10s", "30s", "60s"],
        }
    }

    pub fn collect(&mut self, cpu: &Cpu, dt: Option<f64>, ctx: &Ctx, out: &mut String) -> bool {
        mtype(out, "zoporter_load_seconds", "gauge");
        mtype(out, "zoporter_load_instant_tasks", "gauge");

        let mut ok = false;
        if let Some(s) = read_str("/proc/loadavg") {
            let t: Vec<&str> = s.split_whitespace().collect();
            if t.len() >= 3 {
                ok = true;
                for (w, i) in [("1m", 0usize), ("5m", 1usize), ("15m", 2usize)] {
                    if let Ok(v) = t[i].parse::<f64>() {
                        metric(
                            out,
                            ctx,
                            "zoporter_load_seconds",
                            &format!("window=\"{w}\",kind=\"kernel\""),
                            v,
                        );
                    }
                }
            }
        }

        // Мгновенная нагрузка: сколько задач реально хотят на CPU или ждут несменяемое состояние
        let instant = (cpu.procs_running + cpu.procs_blocked) as f64;
        metric(out, ctx, "zoporter_load_instant_tasks", "", instant);

        // Наш собственный EWMA с честным окном — то, чего не умеет ядро
        if let Some(d) = dt {
            if d > 0.0 {
                for i in 0..3 {
                    let tau = self.taus[i];
                    let e = match self.ewma[i] {
                        None => instant,
                        Some(p) => p + (instant - p) * (1.0 - (-d / tau).exp()),
                    };
                    self.ewma[i] = Some(e);
                    metric(
                        out,
                        ctx,
                        "zoporter_load_seconds",
                        &format!("window=\"{}\",kind=\"ewma\"", self.win[i]),
                        e,
                    );
                }
            }
        }
        ok
    }
}
