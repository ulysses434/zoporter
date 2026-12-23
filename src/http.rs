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
    // Дочитываем заголовок целиком (до 8 KiB): один read() мог обрезаться на
    // середине запроса с длинными заголовками. Обрыв/таймаут — не паника.
    let mut buf: Vec<u8> = Vec::with_capacity(1536);
    let mut tmp = [0u8; 1024];
    while buf.len() < 8192 {
        match sock.read(&mut tmp) {
            Ok(0) => break,
            Ok(m) => {
                buf.extend_from_slice(&tmp[..m]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break, // таймаут/обрыв — отвечаем по прочитанному
        }
    }
    if buf.is_empty() {
        return Ok(());
    }
    let req = String::from_utf8_lossy(&buf);
    let path = request_target(&req);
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

/// Целевой путь из request-line: второй токен, query отброшен.
fn request_target(req: &str) -> &str {
    let path = req
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("");
    path.split('?').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        assert_eq!(
            request_target("GET /metrics HTTP/1.1\r\nHost: x\r\n"),
            "/metrics"
        );
        assert_eq!(request_target("GET /metrics?x=1 HTTP/1.1\r\n"), "/metrics");
        assert_eq!(request_target("GET / HTTP/1.1\r\n"), "/");
        assert_eq!(request_target("GET /metrics HTTP/1.1"), "/metrics"); // без \r\n
        assert_eq!(request_target("GARBAGE\r\n"), "");
        assert_eq!(request_target(""), "");
        assert_eq!(request_target("\r\nGET /metrics HTTP/1.1"), ""); // первая строка пуста
    }
}
