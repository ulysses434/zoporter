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
mod sampler;
mod thermal;
mod util;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sampler::Sampler;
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
                a.listen = it
                    .next()
                    .ok_or("--listen требует значение")?;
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
                let (k, v) = kv.split_once('=').ok_or("--label формат k=v")?;
                a.extra.push((k.to_string(), v.to_string()));
            }
            "--once" => a.once = true,
            "--path-rootfs" => {
                a.rootfs = it.next().ok_or("--path-rootfs требует значение")?;
            }
            "-h" | "--help" => {
                println!(
                    "zoporter {} — лёгкий экспортёр метрик\n\
                     \n\
                     Usage: zoporter [--listen 0.0.0.0:5500] [--interval-secs 1]\n\
                            [--instance NAME] [--ip IP] [--role ROLE]\n\
                            [--label k=v ...] [--path-rootfs /host] [--once]\n\
                     \n\
                     --listen         адрес HTTP /metrics (pull для vmagent)\n\
                     --interval-secs  период сбора, 1..60 (по умолчанию 1)\n\
                     --instance       имя хоста в парке (по умолчанию hostname)\n\
                     --ip             IP-адрес хоста (метка ip в build_info)\n\
                     --role           назначение хоста: opi, server, mac...\n\
                     --label k=v      дополнительная метка на все серии (повторяемо)\n\
                     --path-rootfs    корень ФС хоста для /proc и /sys (контейнер: /host)\n\
                     --once           один снимок в stdout и выход (диагностика)",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => return Err(format!("неизвестный аргумент: {other}")),
        }
    }
    Ok(a)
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
        util::esc(&if args.role.is_empty() { "unknown".to_string() } else { args.role.clone() }),
    );

    if args.once {
        let _ = sampler.collect(&ctx);
        std::thread::sleep(Duration::from_millis(300));
        let text = sampler.collect(&ctx);
        print!("{text}");
        return;
    }

    let state: http::Shared = Arc::new(Mutex::new(Arc::new(String::from(
        "# zoporter warming up: первый снимок будет готов после второго тика\n",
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
