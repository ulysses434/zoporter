// Счётчики стека TCP/UDP из /proc/net/snmp и /proc/net/netstat — «сеть гниёт»
// видно до жалоб: ретраны, таймауты, переполнения listen-очереди, ошибки сокетов.
// Читаем от имени pid 1: /proc/net — магический симлинк на netns ЧИТАТЕЛЯ,
// в контейнере иначе мерили бы свой veth-стеки, а не хостовый (как в net.rs).
// Формат файлов — пары строк: заголовок имён, затем строка значений с тем же
// префиксом протокола.

use crate::util::{metric, mtype, read_str, Ctx};

/// (протокол, поле, наша метрика, тип)
static WANTS: [(&str, &str, &str, &str); 19] = [
    (
        "Tcp",
        "ActiveOpens",
        "zoporter_net_tcp_active_opens_total",
        "counter",
    ),
    (
        "Tcp",
        "PassiveOpens",
        "zoporter_net_tcp_passive_opens_total",
        "counter",
    ),
    (
        "Tcp",
        "AttemptFails",
        "zoporter_net_tcp_attempt_fails_total",
        "counter",
    ),
    (
        "Tcp",
        "EstabResets",
        "zoporter_net_tcp_established_resets_total",
        "counter",
    ),
    ("Tcp", "CurrEstab", "zoporter_net_tcp_established", "gauge"),
    ("Tcp", "InSegs", "zoporter_net_tcp_in_segs_total", "counter"),
    (
        "Tcp",
        "OutSegs",
        "zoporter_net_tcp_out_segs_total",
        "counter",
    ),
    (
        "Tcp",
        "RetransSegs",
        "zoporter_net_tcp_retrans_segs_total",
        "counter",
    ),
    (
        "Tcp",
        "InErrs",
        "zoporter_net_tcp_in_errors_total",
        "counter",
    ),
    (
        "Tcp",
        "OutRsts",
        "zoporter_net_tcp_out_resets_total",
        "counter",
    ),
    (
        "Udp",
        "InDatagrams",
        "zoporter_net_udp_in_datagrams_total",
        "counter",
    ),
    (
        "Udp",
        "NoPorts",
        "zoporter_net_udp_no_ports_total",
        "counter",
    ),
    (
        "Udp",
        "InErrors",
        "zoporter_net_udp_in_errors_total",
        "counter",
    ),
    (
        "Udp",
        "OutDatagrams",
        "zoporter_net_udp_out_datagrams_total",
        "counter",
    ),
    (
        "Udp",
        "RcvbufErrors",
        "zoporter_net_udp_rcvbuf_errors_total",
        "counter",
    ),
    (
        "Udp",
        "SndbufErrors",
        "zoporter_net_udp_sndbuf_errors_total",
        "counter",
    ),
    (
        "TcpExt",
        "ListenOverflows",
        "zoporter_net_tcp_listen_overflows_total",
        "counter",
    ),
    (
        "TcpExt",
        "ListenDrops",
        "zoporter_net_tcp_listen_drops_total",
        "counter",
    ),
    (
        "TcpExt",
        "TCPTimeouts",
        "zoporter_net_tcp_timeouts_total",
        "counter",
    ),
];

/// Пары «Proto: имена» / «Proto: значения» -> [(proto, поле, значение)].
fn parse_pairs(text: &str) -> Vec<(String, String, f64)> {
    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(head) = lines.next() {
        let Some((proto, _)) = head.split_once(':') else {
            continue;
        };
        let names: Vec<&str> = head.split_whitespace().skip(1).collect();
        let Some(vals) = lines.next() else { break };
        // значения обязаны идти парой к тому же протоколу — иначе съехали
        let Some((vproto, _)) = vals.split_once(':') else {
            continue;
        };
        if vproto != proto {
            continue;
        }
        let vals: Vec<&str> = vals.split_whitespace().skip(1).collect();
        for (n, v) in names.iter().zip(vals) {
            if let Ok(f) = v.parse::<f64>() {
                out.push((proto.to_string(), n.to_string(), f));
            }
        }
    }
    out
}

fn collect_file(path: &str, rendered: &mut String, ctx: &Ctx) {
    let path1 = format!("/proc/1/net/{}", path.rsplit('/').next().unwrap_or(path));
    let Some(text) = read_str(&path1).or_else(|| read_str(path)) else {
        return;
    };
    for (proto, field, v) in parse_pairs(&text) {
        if let Some((_, _, name, _)) = WANTS.iter().find(|(p, f, ..)| *p == proto && *f == field) {
            metric(rendered, ctx, name, "", v);
        }
    }
}

pub fn collect(ctx: &Ctx, out: &mut String) {
    let mut rendered = String::new();
    collect_file("/proc/net/snmp", &mut rendered, ctx);
    collect_file("/proc/net/netstat", &mut rendered, ctx);
    if rendered.is_empty() {
        return;
    }
    for (proto, field, name, kind) in WANTS.iter() {
        let _ = (proto, field);
        if rendered.contains(&format!("{name}{{")) {
            mtype(out, name, kind);
        }
    }
    out.push_str(&rendered);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_fixture() {
        let snmp = "Tcp: RtoAlgorithm RtoMin RtoMax MaxConn ActiveOpens PassiveOpens AttemptFails EstabResets CurrEstab InSegs OutSegs RetransSegs InErrs OutRsts\nTcp: 1 200 120000 -1 8786 5623 837 2912 21 1210951 1174794 2399 10 4037\nUdp: InDatagrams NoPorts InErrors OutDatagrams RcvbufErrors SndbufErrors InCsumErrors IgnoredMulti MemErrors\nUdp: 9093015 433 0 233261 0 0 0 0 0\n";
        let p = parse_pairs(snmp);
        let get = |pr: &str, f: &str| p.iter().find(|(a, b, _)| a == pr && b == f).map(|x| x.2);
        assert_eq!(get("Tcp", "ActiveOpens"), Some(8786.0));
        assert_eq!(get("Tcp", "CurrEstab"), Some(21.0));
        assert_eq!(get("Tcp", "RetransSegs"), Some(2399.0));
        assert_eq!(get("Udp", "InDatagrams"), Some(9093015.0));
        assert_eq!(get("Tcp", "MaxConn"), Some(-1.0)); // «выключен» — парсится, но не запрошен
        assert_eq!(get("Udp", "MemErrors"), Some(0.0));

        // съехавшая пара (значения от другого протокола) игнорируется
        let bad = "Udp: a b\nTcp: 1 2\n";
        assert!(parse_pairs(bad).is_empty());
        // строки без «:» и хвост без пары
        assert!(parse_pairs("мусор\nTcp: A B\n").is_empty());
    }

    #[test]
    fn wants_keys_unique() {
        // InErrors встречается у Tcp (InErrs) и Udp — имена метрик не должны сталкиваться
        let mut names: Vec<&str> = WANTS.iter().map(|(_, _, n, _)| *n).collect();
        names.sort();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before);
    }
}
