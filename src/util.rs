use std::fs;

pub fn read_str(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

pub fn read_u64(path: &str) -> Option<u64> {
    read_str(path).and_then(|s| {
        s.trim()
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<u64>().ok())
    })
}

pub fn read_i64(path: &str) -> Option<i64> {
    read_str(path).and_then(|s| {
        s.trim()
            .split_whitespace()
            .next()
            .and_then(|t| t.parse::<i64>().ok())
    })
}

pub fn list_dir(path: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(path)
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
    let rev: String = name.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    if rev.is_empty() {
        9_999
    } else {
        rev.chars().rev().collect::<String>().parse().unwrap_or(9_999)
    }
}

/// Форматирование значения Prometheus: без экспоненты, без хвостового мусора
pub fn fmt_f64(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "+Inf".into() } else { "-Inf".into() };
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
