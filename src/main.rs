mod containers;
mod cpu;
mod disk;
mod freq;
mod fs;
mod http;
mod info;
mod load;
mod mem;
mod net;
mod psi;
mod sampler;
mod snmp;
mod thermal;
mod util;

use sampler::Sampler;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use util::Ctx;

struct Args {
    listen: String,
    interval: Duration,
    instance: String,
    ip: String,
    role: String,
    extra: Vec<(String, String)>,
    once: bool,
    rootfs: String,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        listen: "0.0.0.0:5500".into(),
        interval: Duration::from_secs(1),
        instance: String::new(),
        ip: String::new(),
        role: String::new(),
        extra: Vec::new(),
        once: false,
        rootfs: String::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--listen" => {
                a.listen = it.next().ok_or("--listen требует значение")?;
            }
            "--interval-secs" => {
                let v: u64 = it
                    .next()
                    .ok_or("--interval-secs требует значение")?
                    .parse()
                    .map_err(|_| "--interval-secs — целое число")?;
                if !(1..=60).contains(&v) {
                    return Err("--interval-secs вне диапазона 1..60".into());
                }
                a.interval = Duration::from_secs(v);
            }
            "--instance" => {
                a.instance = it.next().ok_or("--instance требует значение")?;
            }
            "--ip" => {
                a.ip = it.next().ok_or("--ip требует значение")?;
            }
            "--role" => {
                a.role = it.next().ok_or("--role требует значение")?;
            }
            "--label" => {
                let kv = it.next().ok_or("--label требует k=v")?;
                add_label(&mut a.extra, &kv)?;
            }
            "--once" => a.once = true,
            "--path-rootfs" => {
                a.rootfs = it.next().ok_or("--path-rootfs требует значение")?;
            }
            "-V" | "--version" => {
                println!("zoporter {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!(
                    "zoporter {} — лёгкий экспортёр метрик\n\
                     \n\
                     Usage: zoporter [--listen 0.0.0.0:5500] [--interval-secs 1]\n\
                            [--instance NAME] [--ip IP] [--role ROLE]\n\
                            [--label k=v ...] [--path-rootfs /host] [--once] [--version]\n\
                     \n\
                     --listen         адрес HTTP /metrics (pull для vmagent)\n\
                     --interval-secs  период сбора, 1..60 (по умолчанию 1)\n\
                     --instance       имя хоста в парке (по умолчанию hostname)\n\
                     --ip             IP-адрес хоста (метка ip в build_info)\n\
                     --role           назначение хоста: opi, server, mac...\n\
                     --label k=v      дополнительная метка на все серии (повторяемо)\n\
                     --path-rootfs    корень ФС хоста для /proc и /sys (контейнер: /host)\n\
                     --once           один снимок в stdout и выход (диагностика)\n\
                     --version        только версия (пробелы в значениях --label экранируются в _)",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => return Err(format!("неизвестный аргумент: {other}")),
        }
    }
    Ok(a)
}

/// Имена меток, которые выдают коллекторы: --label с таким именем удвоил бы
/// label в одной серии и сломал экспозицию. instance занят всегда.
const RESERVED_LABELS: [&str; 19] = [
    "instance",
    "cpu",
    "mode",
    "policy",
    "level",
    "chip",
    "input",
    "label",
    "kind",
    "field",
    "device",
    "direction",
    "window",
    "id",
    "qos",
    "pod_uid",
    "pod",
    "namespace",
    "resource",
];

fn valid_label_key(k: &str) -> bool {
    let mut ch = k.chars();
    match ch.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    ch.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn add_label(extra: &mut Vec<(String, String)>, kv: &str) -> Result<(), String> {
    let (k, v) = kv.split_once('=').ok_or("--label формат k=v")?;
    if !valid_label_key(k) {
        return Err(format!(
            "--label: имя метки «{k}» должно быть [a-zA-Z_][a-zA-Z0-9_]*"
        ));
    }
    if k.starts_with("__") {
        return Err("--label: префикс __ зарезервирован Prometheus".into());
    }
    if RESERVED_LABELS.contains(&k) {
        return Err(format!("--label: метка «{k}» занята коллекторами"));
    }
    if extra.iter().any(|(ek, _)| ek == k) {
        return Err(format!("--label: дубликат метки «{k}»"));
    }
    extra.push((k.to_string(), v.to_string()));
    Ok(())
}

fn main() {
    let args = parse_args().unwrap_or_else(|e| {
        eprintln!("zoporter: {e}");
        std::process::exit(2);
    });
    util::set_rootfs(&args.rootfs);

    let instance = if args.instance.is_empty() {
        util::esc(&info::hostname())
    } else {
        util::esc(&args.instance)
    };
    let mut base = format!("instance=\"{instance}\"");
    for (k, v) in &args.extra {
        base.push_str(&format!(",{}=\"{}\"", util::esc(k), util::esc(v)));
    }
    let ctx = Ctx { base };
    let mut sampler = Sampler::with_info(
        util::esc(&args.ip),
        util::esc(&if args.role.is_empty() {
            "unknown".to_string()
        } else {
            args.role.clone()
        }),
    );

    if args.once {
        let _ = sampler.collect(&ctx);
        std::thread::sleep(Duration::from_millis(300));
        let text = sampler.collect(&ctx);
        print!("{text}");
        return;
    }

    let state: http::Shared = Arc::new(Mutex::new(Arc::new(String::from(
        "# zoporter warming up: первый снимок собирается\n",
    ))));
    {
        let state = state.clone();
        let interval = args.interval;
        std::thread::spawn(move || {
            let mut next = Instant::now();
            loop {
                let text = sampler.collect(&ctx);
                {
                    let mut g = state.lock().unwrap();
                    *g = Arc::new(text);
                }
                next += interval;
                let now = Instant::now();
                if next <= now {
                    next = now + interval; // были залипания (SD/стоп-мир) — не догоняем толпой
                }
                std::thread::sleep(next - now);
            }
        });
    }
    http::serve(&args.listen, state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_key_rules() {
        assert!(valid_label_key("role2"));
        assert!(valid_label_key("_rack"));
        assert!(valid_label_key("Rack"));
        assert!(!valid_label_key(""));
        assert!(!valid_label_key("2nd"));
        assert!(!valid_label_key("my-label"));
        assert!(!valid_label_key("my label"));
        assert!(!valid_label_key("метка"));
    }

    #[test]
    fn add_label_accepts_and_rejects() {
        let mut v = Vec::new();
        add_label(&mut v, "rack=a1").unwrap();
        add_label(&mut v, "zone=").unwrap(); // пустое значение допустимо
        add_label(&mut v, "a=b=c").unwrap(); // '=' внутри значения
        assert_eq!(v.len(), 3);
        assert_eq!(v[2].1, "b=c");
        assert!(add_label(&mut v, "rack=b2").is_err()); // дубликат
        assert!(add_label(&mut v, "instance=x").is_err()); // зарезервирована
        assert!(add_label(&mut v, "kind=x").is_err());
        assert!(add_label(&mut v, "__name__=x").is_err());
        assert!(add_label(&mut v, "novalue").is_err());
        assert!(add_label(&mut v, "=v").is_err());
    }
}
