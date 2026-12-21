use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Shared = Arc<Mutex<Arc<String>>>;

pub fn serve(listen: &str, state: Shared) {
    let l = match TcpListener::bind(listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("zoporter: bind {listen}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "zoporter {} listening on http://{}/metrics",
        env!("CARGO_PKG_VERSION"),
        listen
    );
    for conn in l.incoming() {
        let Ok(sock) = conn else { continue };
        let st = state.clone();
        std::thread::spawn(move || {
            let _ = handle(sock, st);
        });
    }
}

fn handle(mut sock: TcpStream, state: Shared) -> std::io::Result<()> {
    sock.set_read_timeout(Some(Duration::from_secs(2)))?;
    sock.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = [0u8; 1024];
    let n = sock.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]);
    let path = req
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("");
    let path = path.split('?').next().unwrap_or(path);
    let (code, reason, ctype, body): (u16, &str, &str, Vec<u8>) = match path {
        "/metrics" => {
            let s = state.lock().unwrap().clone();
            (
                200,
                "OK",
                "text/plain; version=0.0.4",
                s.as_bytes().to_vec(),
            )
        }
        "/healthz" => (200, "OK", "text/plain; charset=utf-8", b"ok".to_vec()),
        "/" => {
            let page = format!(
                "<html><head><title>zoporter</title></head><body><h2>zoporter {}</h2><a href=\"/metrics\">/metrics</a></body></html>\n",
                env!("CARGO_PKG_VERSION")
            );
            (200, "OK", "text/html; charset=utf-8", page.into_bytes())
        }
        _ => (
            404,
            "Not Found",
            "text/plain; charset=utf-8",
            b"not found: use /metrics".to_vec(),
        ),
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes())?;
    sock.write_all(&body)?;
    sock.flush()
}
