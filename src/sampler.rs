use crate::util::{metric, mtype, Ctx};
use crate::{containers, cpu, disk, freq, fs, info, load, mem, net, psi, snmp, thermal};
use std::time::Instant;

pub struct Sampler {
    cpu: cpu::Cpu,
    load: load::Load,
    disk: disk::Disk,
    net: net::Net,
    board: String,
    ip: String,
    role: String,
    ticks: u64,
    fails: u64,
    last_interval: f64,
    last_duration: f64,
    last_tick: Option<Instant>,
}

impl Sampler {
    pub fn with_info(ip: String, role: String) -> Self {
        let mut s = Self::new();
        s.ip = ip;
        s.role = role;
        s
    }

    pub fn new() -> Self {
        Sampler {
            cpu: cpu::Cpu::new(),
            load: load::Load::new(),
            disk: disk::Disk::new(),
            net: net::Net::new(),
            board: info::board(),
            ip: String::new(),
            role: String::new(),
            ticks: 0,
            fails: 0,
            last_interval: 0.0,
            last_duration: 0.0,
            last_tick: None,
        }
    }

    pub fn collect(&mut self, ctx: &Ctx) -> String {
        let t0 = Instant::now();
        let dt = self.last_tick.map(|p| t0.duration_since(p).as_secs_f64());
        self.last_interval = dt.unwrap_or(0.0);
        self.last_tick = Some(t0);

        let mut out = String::with_capacity(96 * 1024);

        let mut ok = true;
        ok &= self.cpu.collect(ctx, dt, &mut out);
        ok &= self.load.collect(&self.cpu, dt, ctx, &mut out);
        cpu::collect_schedstat(ctx, &mut out);
        thermal::collect(ctx, &mut out);
        freq::collect(ctx, &mut out);
        ok &= mem::collect(ctx, &mut out);
        mem::vmstat(ctx, &mut out);
        psi::collect(ctx, &mut out);
        snmp::collect(ctx, &mut out);
        fs::collect(ctx, &mut out);
        ok &= containers::collect(ctx, &mut out);
        ok &= self.disk.collect(dt, ctx, &mut out);
        ok &= self.net.collect(dt, ctx, &mut out);
        info::collect(&self.board, &self.ip, &self.role, ctx, &mut out);

        self.ticks += 1;
        if !ok {
            self.fails += 1;
        }
        self.last_duration = t0.elapsed().as_secs_f64();

        mtype(&mut out, "zoporter_sample_interval_seconds", "gauge");
        mtype(&mut out, "zoporter_collect_duration_seconds", "gauge");
        mtype(&mut out, "zoporter_ticks_total", "counter");
        mtype(&mut out, "zoporter_collect_failures_total", "counter");
        if self.last_interval > 0.0 {
            metric(
                &mut out,
                ctx,
                "zoporter_sample_interval_seconds",
                "",
                // честный период между стартами сборов; раньше сюда попадала
                // ещё и duration, из-за чего метрика врала на ~1-2%
                self.last_interval,
            );
        }
        metric(
            &mut out,
            ctx,
            "zoporter_collect_duration_seconds",
            "",
            self.last_duration,
        );
        metric(&mut out, ctx, "zoporter_ticks_total", "", self.ticks as f64);
        metric(
            &mut out,
            ctx,
            "zoporter_collect_failures_total",
            "",
            self.fails as f64,
        );
        out
    }
}
