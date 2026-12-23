use crate::util::{metric, mtype, read_str, Ctx};
use std::collections::BTreeMap;

/// Только базовые физические устройства; loop/ram/zram/boot-области/партиции — мимо.
fn is_base(n: &str) -> bool {
    if let Some(rest) = n.strip_prefix("mmcblk") {
        // mmcblk0 — да; mmcblk0p2 / mmcblk0boot0 — нет
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
    } else if let Some(rest) = n.strip_prefix("nvme") {
        // nvme0n1 — да; nvme0n1p1 — нет
        match rest.find('n') {
            Some(i) => {
                let (a, b) = (&rest[..i], &rest[i + 1..]);
                !a.is_empty()
                    && !b.is_empty()
                    && a.chars().all(|c| c.is_ascii_digit())
                    && b.chars().all(|c| c.is_ascii_digit())
            }
            None => false,
        }
    } else if let Some(rest) = n
        .strip_prefix("sd")
        .or(n.strip_prefix("hd"))
        .or(n.strip_prefix("vd"))
        .or(n.strip_prefix("xvd"))
    {
        // sda — да; sda2, sr0 — нет
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase())
    } else {
        false
    }
}

pub struct Disk {
    prev: BTreeMap<String, [u64; 11]>,
    first: bool,
}

/// Строка /proc/diskstats -> (устройство, 11 счётчиков). Чужие имена и
/// короткие (старые ядра без секций) строки -> None.
fn parse_stat_line(line: &str) -> Option<(String, [u64; 11])> {
    let t: Vec<&str> = line.split_whitespace().collect();
    if t.len() < 14 {
        return None;
    }
    let name = t[2];
    if !is_base(name) {
        return None;
    }
    let mut a = [0u64; 11];
    for (i, slot) in a.iter_mut().enumerate() {
        *slot = t[3 + i].parse().unwrap_or(0);
    }
    Some((name.to_string(), a))
}

impl Disk {
    pub fn new() -> Self {
        Disk {
            prev: BTreeMap::new(),
            first: true,
        }
    }

    pub fn collect(&mut self, dt: Option<f64>, ctx: &Ctx, out: &mut String) -> bool {
        let Some(f) = read_str("/proc/diskstats") else {
            return false;
        };
        let mut cur: BTreeMap<String, [u64; 11]> = BTreeMap::new();
        for line in f.lines() {
            if let Some((name, a)) = parse_stat_line(line) {
                cur.insert(name, a);
            }
        }

        // [0]reads [1]rd_merged [2]rd_sectors [3]rd_ms [4]writes [5]wr_merged
        // [6]wr_sectors [7]wr_ms [8]inflight [9]io_ms [10]weighted_ms
        mtype(out, "zoporter_disk_reads_total", "counter");
        mtype(out, "zoporter_disk_writes_total", "counter");
        mtype(out, "zoporter_disk_read_bytes_total", "counter");
        mtype(out, "zoporter_disk_write_bytes_total", "counter");
        mtype(out, "zoporter_disk_io_time_seconds_total", "counter");
        mtype(out, "zoporter_disk_inflight", "gauge");
        for (dev, a) in &cur {
            let lbl = format!("device=\"{dev}\"");
            metric(out, ctx, "zoporter_disk_reads_total", &lbl, a[0] as f64);
            metric(out, ctx, "zoporter_disk_writes_total", &lbl, a[4] as f64);
            metric(
                out,
                ctx,
                "zoporter_disk_read_bytes_total",
                &lbl,
                a[2] as f64 * 512.0,
            );
            metric(
                out,
                ctx,
                "zoporter_disk_write_bytes_total",
                &lbl,
                a[6] as f64 * 512.0,
            );
            metric(
                out,
                ctx,
                "zoporter_disk_io_time_seconds_total",
                &lbl,
                a[9] as f64 / 1000.0,
            );
            metric(out, ctx, "zoporter_disk_inflight", &lbl, a[8] as f64);
        }

        if !self.first {
            if let Some(d) = dt {
                if d > 0.0 {
                    mtype(out, "zoporter_disk_ops_per_sec", "gauge");
                    mtype(out, "zoporter_disk_bytes_per_sec", "gauge");
                    mtype(out, "zoporter_disk_io_util_pct", "gauge");
                    mtype(out, "zoporter_disk_await_ms", "gauge");
                    mtype(out, "zoporter_disk_queue_avg", "gauge");
                    for (dev, a) in &cur {
                        let Some(p) = self.prev.get(dev) else {
                            continue;
                        };
                        let rd = a[0].saturating_sub(p[0]);
                        let wr = a[4].saturating_sub(p[4]);
                        let rbytes = a[2].saturating_sub(p[2]) as f64 * 512.0;
                        let wbytes = a[6].saturating_sub(p[6]) as f64 * 512.0;
                        let io_ms = a[9].saturating_sub(p[9]) as f64;
                        let lbl = format!("device=\"{dev}\"");
                        metric(
                            out,
                            ctx,
                            "zoporter_disk_ops_per_sec",
                            &format!("{lbl},direction=\"read\""),
                            rd as f64 / d,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_disk_ops_per_sec",
                            &format!("{lbl},direction=\"write\""),
                            wr as f64 / d,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_disk_bytes_per_sec",
                            &format!("{lbl},direction=\"read\""),
                            rbytes / d,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_disk_bytes_per_sec",
                            &format!("{lbl},direction=\"write\""),
                            wbytes / d,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_disk_io_util_pct",
                            &lbl,
                            100.0 * io_ms / (d * 1000.0),
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_disk_queue_avg",
                            &lbl,
                            a[10].saturating_sub(p[10]) as f64 / (d * 1000.0),
                        );
                        let comp = rd + wr;
                        if comp > 0 {
                            let ms = (a[3].saturating_sub(p[3]) + a[7].saturating_sub(p[7])) as f64;
                            metric(out, ctx, "zoporter_disk_await_ms", &lbl, ms / comp as f64);
                        }
                    }
                }
            }
        }
        self.prev = cur;
        self.first = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_devices() {
        for n in [
            "sda", "sdb", "vda", "xvda", "hda", "mmcblk0", "mmcblk1", "nvme0n1", "nvme1n1",
        ] {
            assert!(is_base(n), "{n}");
        }
        for n in [
            "loop0",
            "ram0",
            "zram0",
            "sda1",
            "sda2",
            "sda15",
            "sr0",
            "mmcblk0p2",
            "mmcblk0boot0",
            "nvme0n1p1",
            "dm-0",
            "md0",
            "fd0",
            "nvme0",
            "mmcblk",
            "",
        ] {
            assert!(!is_base(n), "{n}");
        }
    }

    #[test]
    fn stat_fixture() {
        let line = " 259       0 nvme0n1 44763 34851 3213898 22734 85270 121204 10190490 175922 0 124196 202210 0 0 0 0 7774 24991";
        let (name, a) = parse_stat_line(line).unwrap();
        assert_eq!(name, "nvme0n1");
        assert_eq!(a[0], 44763); // reads
        assert_eq!(a[2], 3213898); // rd sectors
        assert_eq!(a[4], 85270); // writes
        assert_eq!(a[6], 10190490); // wr sectors
        assert_eq!(a[8], 0); // inflight
        assert_eq!(a[9], 124196); // io_ms
        assert_eq!(a[10], 202210); // weighted_ms
                                   // партиция, чужое имя, короткая строка — мимо
        assert!(
            parse_stat_line(" 259 1 nvme0n1p1 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16").is_none()
        );
        assert!(parse_stat_line(" 7 0 loop0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17").is_none());
        assert!(parse_stat_line(" 8 0 sda 1 2 3").is_none());
    }
}
