use crate::util::{esc, metric, mtype, read_str, Ctx};

/// Паспорт машины для зоопарка: device-tree (ARM/SBC) -> DMI (серверы x86) -> unknown
pub fn board() -> String {
    if let Some(m) = read_str("/proc/device-tree/model") {
        let m = m.trim_matches('\0').trim();
        if !m.is_empty() {
            return esc(m);
        }
    }
    if let Some(m) = read_str("/sys/class/dmi/id/product_name") {
        let m = m.trim();
        if !m.is_empty() {
            return esc(m);
        }
    }
    "unknown".to_string()
}

pub fn hostname() -> String {
    // /proc/sys/kernel/hostname динамический (UTS): в контейнере вернёт id контейнера.
    // С rootfs берём статическое имя хоста из /host/etc/hostname.
    if !crate::util::rootfs().is_empty() {
        if let Some(h) = read_str("/etc/hostname") {
            let h = h.trim();
            if !h.is_empty() {
                return h.to_string();
            }
        }
    }
    read_str("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

pub fn collect(board: &str, ip: &str, role: &str, ctx: &Ctx, out: &mut String) {
    mtype(out, "zoporter_build_info", "gauge");
    metric(
        out,
        ctx,
        "zoporter_build_info",
        &format!(
            "version=\"{}\",os=\"{}\",arch=\"{}\",board=\"{}\",ip=\"{}\",host_role=\"{}\"",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            board,
            ip,
            role
        ),
        1.0,
    );
    mtype(out, "zoporter_uptime_seconds", "gauge");
    if let Some(u) = read_str("/proc/uptime") {
        if let Some(v) = u
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<f64>().ok())
        {
            metric(out, ctx, "zoporter_uptime_seconds", "", v);
        }
    }
    // epoch загрузки: время() минус uptime страдает от NTP-скауков, btime точен
    mtype(out, "zoporter_boot_time_seconds", "gauge");
    if let Some(s) = read_str("/proc/stat") {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("btime ") {
                if let Ok(t) = v.trim().parse::<f64>() {
                    metric(out, ctx, "zoporter_boot_time_seconds", "", t);
                }
                break;
            }
        }
    }
}
