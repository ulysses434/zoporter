use crate::util::{metric, mtype, read_str, Ctx};
use std::collections::BTreeMap;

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

/// Строка /proc/net/dev -> (устройство, 16 счётчиков). Заголовки без «:»,
/// пустые имена, исключения и короткие строки -> None.
fn parse_dev_line(line: &str) -> Option<(String, [u64; 16])> {
    let (n, rest) = line.split_once(':')?;
    let name = n.trim();
    if name.is_empty() || is_excluded(name) {
        return None;
    }
    let t: Vec<&str> = rest.split_whitespace().collect();
    if t.len() < 16 {
        return None;
    }
    let mut a = [0u64; 16];
    for (i, slot) in a.iter_mut().enumerate() {
        *slot = t[i].parse().unwrap_or(0);
    }
    Some((name.to_string(), a))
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
            if let Some((name, a)) = parse_dev_line(line) {
                cur.insert(name, a);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_rules() {
        assert!(is_excluded("lo"));
        assert!(is_excluded("veth1a2b@if7"));
        assert!(is_excluded("docker0"));
        assert!(is_excluded("br-9f8e7d"));
        assert!(is_excluded("tunl0"));
        assert!(is_excluded("tap0"));
        assert!(is_excluded("kube-ipvs0"));
        assert!(is_excluded("flannel.1"));
        assert!(is_excluded("cni0"));
        for n in ["eth0", "enp3s0", "wlan0", "dummy0", "lo0"] {
            assert!(!is_excluded(n), "{n}");
        }
    }

    #[test]
    fn dev_fixture() {
        // реальные строки заголовка содержат '|' и нет ':'
        assert!(parse_dev_line(
            " Inter-|   Receive                                                |  Transmit"
        )
        .is_none());
        assert!(parse_dev_line(" face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed").is_none());
        let eth0 = "  eth0:129631421  102345    12    0     0     3     0          0    987654321  765432     0     2    0    0     0       0";
        let (name, a) = parse_dev_line(eth0).unwrap();
        assert_eq!(name, "eth0");
        assert_eq!(a[0], 129631421); // rx bytes
        assert_eq!(a[1], 102345); // rx packets
        assert_eq!(a[8], 987654321); // tx bytes
        assert_eq!(a[9], 765432); // tx packets
        assert!(parse_dev_line("    lo:1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16").is_none()); // lo
        assert!(parse_dev_line("  veth9a8b:1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16").is_none());
        assert!(parse_dev_line("  eth0:1 2 3").is_none()); // короткий
    }
}
