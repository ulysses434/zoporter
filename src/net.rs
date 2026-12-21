use std::collections::BTreeMap;
use crate::util::{metric, mtype, read_str, Ctx};

fn is_excluded(name: &str) -> bool {
    if name == "lo" {
        return true;
    }
    const BLACK: [&str; 8] = [
        "veth", "docker", "br-", "tunl", "tap", "kube", "flannel", "cni",
    ];
    BLACK.iter().any(|p| name.starts_with(p))
}

pub struct Net {
    prev: BTreeMap<String, [u64; 16]>,
    first: bool,
}

impl Net {
    pub fn new() -> Self {
        Net {
            prev: BTreeMap::new(),
            first: true,
        }
    }

    pub fn collect(&mut self, dt: Option<f64>, ctx: &Ctx, out: &mut String) -> bool {
        // /proc/net — магический симлинк на netns читающего процесса: в контейнере
        // "net/dev" вернул бы veth контейнера. pid 1 = netns хоста (как и mounts в fs.rs).
        let Some(f) = read_str("/proc/1/net/dev").or_else(|| read_str("/proc/net/dev")) else {
            return false;
        };
        let mut cur: BTreeMap<String, [u64; 16]> = BTreeMap::new();
        for line in f.lines() {
            let Some((n, rest)) = line.split_once(':') else {
                continue; // строки заголовка
            };
            let name = n.trim();
            if name.is_empty() || is_excluded(name) {
                continue;
            }
            let t: Vec<&str> = rest.split_whitespace().collect();
            if t.len() < 16 {
                continue;
            }
            let mut a = [0u64; 16];
            for (i, slot) in a.iter_mut().enumerate() {
                *slot = t[i].parse().unwrap_or(0);
            }
            cur.insert(name.to_string(), a);
        }

        // rx: 0 bytes, 1 packets, 2 errs, 3 drop; tx: 8, 9, 10, 11
        mtype(out, "zoporter_net_bytes_total", "counter");
        mtype(out, "zoporter_net_packets_total", "counter");
        mtype(out, "zoporter_net_errs_total", "counter");
        mtype(out, "zoporter_net_drops_total", "counter");
        for (dev, a) in &cur {
            let lrx = format!("device=\"{dev}\",direction=\"rx\"");
            let ltx = format!("device=\"{dev}\",direction=\"tx\"");
            metric(out, ctx, "zoporter_net_bytes_total", &lrx, a[0] as f64);
            metric(out, ctx, "zoporter_net_bytes_total", &ltx, a[8] as f64);
            metric(out, ctx, "zoporter_net_packets_total", &lrx, a[1] as f64);
            metric(out, ctx, "zoporter_net_packets_total", &ltx, a[9] as f64);
            metric(out, ctx, "zoporter_net_errs_total", &lrx, a[2] as f64);
            metric(out, ctx, "zoporter_net_errs_total", &ltx, a[10] as f64);
            metric(out, ctx, "zoporter_net_drops_total", &lrx, a[3] as f64);
            metric(out, ctx, "zoporter_net_drops_total", &ltx, a[11] as f64);
        }

        if !self.first {
            if let Some(d) = dt {
                if d > 0.0 {
                    mtype(out, "zoporter_net_bytes_per_sec", "gauge");
                    for (dev, a) in &cur {
                        let Some(p) = self.prev.get(dev) else {
                            continue;
                        };
                        let rx = a[0].saturating_sub(p[0]) as f64 / d;
                        let tx = a[8].saturating_sub(p[8]) as f64 / d;
                        metric(
                            out,
                            ctx,
                            "zoporter_net_bytes_per_sec",
                            &format!("device=\"{dev}\",direction=\"rx\""),
                            rx,
                        );
                        metric(
                            out,
                            ctx,
                            "zoporter_net_bytes_per_sec",
                            &format!("device=\"{dev}\",direction=\"tx\""),
                            tx,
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
