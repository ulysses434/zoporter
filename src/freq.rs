use crate::util::{list_dir, metric, mtype, read_str, read_u64, trailing_num, Ctx};

/// Частоты DVFS-политик в стиле node_exporter: только сырые значения,
/// «троттлинг» выводится запросом (cur/max под нагрузкой), а не здесь.
/// Плюс счётчики реальных тепловых троттлинг-событий (x86 thermal_throttle).
pub fn collect(ctx: &Ctx, out: &mut String) {
    let mut policies: Vec<String> = list_dir("/sys/devices/system/cpu/cpufreq")
        .into_iter()
        .filter(|d| d.starts_with("policy"))
        .collect();
    if !policies.is_empty() {
        policies.sort_by_key(|p| trailing_num(p));
        mtype(out, "zoporter_cpu_scaling_frequency_hertz", "gauge");
        mtype(out, "zoporter_cpu_scaling_frequency_min_hertz", "gauge");
        mtype(out, "zoporter_cpu_scaling_frequency_max_hertz", "gauge");
        mtype(out, "zoporter_cpu_frequency_min_hertz", "gauge");
        mtype(out, "zoporter_cpu_frequency_max_hertz", "gauge");
        mtype(out, "zoporter_cpu_frequency_performance_governed", "gauge");
        for p in &policies {
            let base = format!("/sys/devices/system/cpu/cpufreq/{p}");
            let lbl = format!("policy=\"{p}\"");
            if let Some(v) = read_u64(&format!("{base}/scaling_cur_freq")) {
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_scaling_frequency_hertz",
                    &lbl,
                    v as f64 * 1000.0,
                );
            }
            if let Some(v) = read_u64(&format!("{base}/scaling_min_freq")) {
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_scaling_frequency_min_hertz",
                    &lbl,
                    v as f64 * 1000.0,
                );
            }
            if let Some(v) = read_u64(&format!("{base}/scaling_max_freq")) {
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_scaling_frequency_max_hertz",
                    &lbl,
                    v as f64 * 1000.0,
                );
            }
            if let Some(v) = read_u64(&format!("{base}/cpuinfo_min_freq")) {
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_frequency_min_hertz",
                    &lbl,
                    v as f64 * 1000.0,
                );
            }
            if let Some(v) = read_u64(&format!("{base}/cpuinfo_max_freq")) {
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_frequency_max_hertz",
                    &lbl,
                    v as f64 * 1000.0,
                );
            }
            if let Some(g) = read_str(&format!("{base}/scaling_governor")) {
                let perf = if g.trim() == "performance" { 1.0 } else { 0.0 };
                metric(
                    out,
                    ctx,
                    "zoporter_cpu_frequency_performance_governed",
                    &lbl,
                    perf,
                );
            }
        }
    }

    // Настоящий троттлинг: счётчики событий ядра (есть на Intel; на AMD/ARM файла нет).
    // Только через util — metadata() в обход --path-rootfs в scratch-контейнере
    // не видел хостового /sys и терял метрики молча (быв. баг v0.5).
    let tt = "/sys/devices/system/cpu/thermal_throttle";
    let mut rendered = String::new();
    for (level, file) in [
        ("package", "package_throttle_count"),
        ("core", "core_throttle_count"),
    ] {
        if let Some(v) = read_u64(&format!("{tt}/{file}")) {
            metric(
                &mut rendered,
                ctx,
                "zoporter_cpu_throttle_events_total",
                &format!("level=\"{level}\""),
                v as f64,
            );
        }
    }
    if !rendered.is_empty() {
        mtype(out, "zoporter_cpu_throttle_events_total", "counter");
        out.push_str(&rendered);
    }
}
