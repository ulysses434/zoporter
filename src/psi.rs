// Хостовый PSI (Pressure Stall Information, ядро >= 4.20): /proc/pressure/{cpu,memory,io}.
// Это прямой измеритель «система стоит», ради которого vmstat-эмуляция
// (mem::vmstat) остаются оба и не мешают.
// avg* в % времени столла, total в секундах (counter, удобно для rate).

use crate::util::{metric, mtype, read_str, Ctx};

/// Одна строка PSI: «some avg10=0.15 avg60=1.20 avg300=3.40 total=999».
fn psi_kv(line: &str, key: &str) -> Option<f64> {
    line.split_whitespace()
        .find_map(|t| t.strip_prefix(key))?
        .parse()
        .ok()
}

/// Файл PSI -> [(kind=some|full, avg10, avg60, avg300, total_µs)].
fn parse_psi(text: &str) -> Vec<(String, f64, f64, f64, f64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(kind) = line.split_whitespace().next() else {
            continue;
        };
        if kind != "some" && kind != "full" {
            continue; // future-proof: «reboot»-строка и пр.
        }
        let (Some(a10), Some(a60), Some(a300), Some(total)) = (
            psi_kv(line, "avg10="),
            psi_kv(line, "avg60="),
            psi_kv(line, "avg300="),
            psi_kv(line, "total="),
        ) else {
            continue;
        };
        out.push((kind.to_string(), a10, a60, a300, total));
    }
    out
}

pub fn collect(ctx: &Ctx, out: &mut String) {
    let mut rendered = String::new();
    for resource in ["cpu", "memory", "io"] {
        let Some(text) = read_str(&format!("/proc/pressure/{resource}")) else {
            continue; // ядро без PSI или без CONFIG_PSI — молчим, vmstat-слой на месте
        };
        for (kind, a10, a60, a300, total) in parse_psi(&text) {
            let lbl = format!("resource=\"{resource}\",kind=\"{kind}\"");
            metric(
                &mut rendered,
                ctx,
                &format!("zoporter_psi_{kind}_avg10"),
                &lbl,
                a10,
            );
            metric(
                &mut rendered,
                ctx,
                &format!("zoporter_psi_{kind}_avg60"),
                &lbl,
                a60,
            );
            metric(
                &mut rendered,
                ctx,
                &format!("zoporter_psi_{kind}_avg300"),
                &lbl,
                a300,
            );
            metric(
                &mut rendered,
                ctx,
                &format!("zoporter_psi_{kind}_total_seconds"),
                &lbl,
                total / 1e6,
            );
        }
    }
    if rendered.is_empty() {
        return;
    }
    for kind in ["some", "full"] {
        for (suf, t) in [
            ("avg10", "gauge"),
            ("avg60", "gauge"),
            ("avg300", "gauge"),
            ("total_seconds", "counter"),
        ] {
            let name = format!("zoporter_psi_{kind}_{suf}");
            if rendered.contains(&format!("{name}{{")) {
                mtype(out, &name, t);
            }
        }
    }
    out.push_str(&rendered);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn psi_fixture() {
        let cpu = "some avg10=0.08 avg60=0.40 avg300=0.04 total=51458758\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
        let v = parse_psi(cpu);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "some");
        assert_eq!(v[0].1, 0.08);
        assert_eq!(v[0].4, 51458758.0);
        assert_eq!(v[1].0, "full");
        assert_eq!(v[1].1, 0.0);

        // ядро может отдавать только some
        let one = parse_psi("some avg10=1.00 avg60=2.00 avg300=3.00 total=9\n");
        assert_eq!(one.len(), 1);
        // мусор/неизвестные строки — мимо
        assert!(parse_psi("reboot some avg10=5 total=1\n").is_empty());
        assert!(parse_psi("some garbage\n").is_empty());
        assert!(parse_psi("").is_empty());
    }

    #[test]
    fn kv_extract() {
        assert_eq!(psi_kv("some avg10=0.15 avg60=1.2", "avg60="), Some(1.2));
        assert_eq!(psi_kv("some avg10=0.15", "total="), None);
    }
}
