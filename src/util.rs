use std::fs;
use std::sync::OnceLock;

/// Корень файловой системы хоста: "" для процесса на хосте, "/host" в контейнере
/// (v0.3.0, по образцу --path.rootfs у node_exporter).
static ROOTFS: OnceLock<String> = OnceLock::new();

pub fn set_rootfs(path: &str) {
    let trimmed = path.trim_end_matches('/').to_string();
    let _ = ROOTFS.set(trimmed);
}

pub fn rootfs() -> &'static str {
    ROOTFS.get().map(String::as_str).unwrap_or("")
}

/// Физический путь для syscalls (statvfs): mountpoint хоста + префикс rootfs.
pub fn host_path(path: &str) -> String {
    format!("{}{}", rootfs(), path)
}

fn full(path: &str) -> String {
    if rootfs().is_empty() {
        path.to_string()
    } else {
        host_path(path)
    }
}

pub fn read_str(path: &str) -> Option<String> {
    fs::read_to_string(full(path)).ok()
}

pub fn read_u64(path: &str) -> Option<u64> {
    read_str(path).and_then(|s| {
        s.split_whitespace()
            .next()
            .and_then(|t| t.parse::<u64>().ok())
    })
}

pub fn read_i64(path: &str) -> Option<i64> {
    read_str(path).and_then(|s| {
        s.split_whitespace()
            .next()
            .and_then(|t| t.parse::<i64>().ok())
    })
}

pub fn list_dir(path: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(full(path))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Числовой суффикс имени: hwmon7 -> 7, policy4 -> 4, temp12 -> 12; нет -> 9999
pub fn trailing_num(name: &str) -> u32 {
    let rev: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if rev.is_empty() {
        9_999
    } else {
        rev.chars()
            .rev()
            .collect::<String>()
            .parse()
            .unwrap_or(9_999)
    }
}

/// Форматирование значения Prometheus: без экспоненты, без хвостового мусора
pub fn fmt_f64(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "+Inf".into()
        } else {
            "-Inf".into()
        };
    }
    if v == 0.0 {
        return "0".into();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{:.0}", v);
    }
    if v.abs() < 1e-3 {
        format!("{:.6}", v)
    } else {
        format!("{:.4}", v)
    }
}

/// Санитизация значения для label: пробелы/табы/переводы -> _, экранирование \ и "
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            ' ' | '\n' | '\t' | '\r' => out.push('_'),
            _ => out.push(c),
        }
    }
    out
}

/// Общие метки для всех серий (instance + пользовательские --label)
pub struct Ctx {
    pub base: String,
}

pub fn metric(out: &mut String, ctx: &Ctx, name: &str, extra: &str, v: f64) {
    out.push_str(name);
    out.push('{');
    out.push_str(&ctx.base);
    if !extra.is_empty() {
        out.push(',');
        out.push_str(extra);
    }
    out.push_str("} ");
    out.push_str(&fmt_f64(v));
    out.push('\n');
}

pub fn mtype(out: &mut String, name: &str, kind: &str) {
    out.push_str("# TYPE ");
    out.push_str(name);
    out.push(' ');
    out.push_str(kind);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_values() {
        assert_eq!(fmt_f64(0.0), "0");
        assert_eq!(fmt_f64(3.0), "3");
        assert_eq!(fmt_f64(-42.0), "-42");
        assert_eq!(fmt_f64(1.0 / 3.0), "0.3333");
        assert_eq!(fmt_f64(0.000123), "0.000123");
        assert_eq!(fmt_f64(123.456789), "123.4568");
        assert_eq!(fmt_f64(f64::NAN), "NaN");
        assert_eq!(fmt_f64(f64::INFINITY), "+Inf");
        assert_eq!(fmt_f64(f64::NEG_INFINITY), "-Inf");
        // Prometheus не любит экспоненту — больших чисел её быть не должно
        let big = fmt_f64(1e20);
        assert!(!big.contains('e'), "{big}");
        assert_eq!(big, "100000000000000000000.0000");
    }

    #[test]
    fn escaping() {
        assert_eq!(esc("simple"), "simple");
        assert_eq!(esc("a b"), "a_b");
        assert_eq!(esc("a\nb\rc\td"), "a_b_c_d");
        assert_eq!(esc("say \"hi\""), "say_\\\"hi\\\"");
        assert_eq!(esc("back\\slash"), "back\\\\slash");
    }

    #[test]
    fn trailing_numbers() {
        assert_eq!(trailing_num("hwmon7"), 7);
        assert_eq!(trailing_num("temp12"), 12);
        assert_eq!(trailing_num("policy0"), 0);
        assert_eq!(trailing_num("coretemp"), 9_999);
        assert_eq!(trailing_num(""), 9_999);
        assert_eq!(trailing_num("hwmon99999999999999"), 9_999); // overflow -> sentinel
    }

    #[test]
    fn metric_line_format() {
        let ctx = Ctx {
            base: "instance=\"h1\"".into(),
        };
        let mut out = String::new();
        metric(&mut out, &ctx, "zoporter_test", "", 1.5);
        metric(&mut out, &ctx, "zoporter_test", "kind=\"x\"", 0.0);
        assert_eq!(
            out,
            "zoporter_test{instance=\"h1\"} 1.5000\nzoporter_test{instance=\"h1\",kind=\"x\"} 0\n"
        );
    }
}
