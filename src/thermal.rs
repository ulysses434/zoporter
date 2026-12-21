use crate::util::{esc, list_dir, metric, mtype, read_i64, read_str, read_u64, trailing_num, Ctx};

/// Температуры: hwmon — первичный источник (стабильные имена чипов),
/// thermal_zone — fallback для ядер/плат без hwmon-склейки.
pub fn collect(ctx: &Ctx, out: &mut String) {
    mtype(out, "zoporter_temperature_celsius", "gauge");
    mtype(out, "zoporter_fan_rpm", "gauge");
    mtype(out, "zoporter_fan_pwm_duty", "gauge");

    let mut chips = list_dir("/sys/class/hwmon");
    chips.sort_by_key(|c| trailing_num(c));
    let mut found = false;

    for hw in &chips {
        let base = format!("/sys/class/hwmon/{hw}");
        let Some(name) = read_str(&format!("{base}/name")) else {
            continue;
        };
        let chip = esc(name.trim());
        let entries = list_dir(&base);

        for e in entries
            .iter()
            .filter(|e| e.starts_with("temp") && e.ends_with("_input"))
        {
            let input = e.trim_end_matches("_input");
            let Some(raw) = read_i64(&format!("{base}/{e}")) else {
                continue;
            };
            let mut lbl = format!("chip=\"{chip}\",input=\"{input}\"");
            if let Some(l) = read_str(&format!("{base}/{input}_label")) {
                let l = esc(l.trim());
                if !l.is_empty() {
                    lbl.push_str(&format!(",label=\"{l}\""));
                }
            }
            metric(out, ctx, "zoporter_temperature_celsius", &lbl, raw as f64 / 1000.0);
            found = true;
        }

        for e in entries
            .iter()
            .filter(|e| e.starts_with("fan") && e.ends_with("_input"))
        {
            if let Some(v) = read_u64(&format!("{base}/{e}")) {
                let input = e.trim_end_matches("_input");
                metric(
                    out,
                    ctx,
                    "zoporter_fan_rpm",
                    &format!("chip=\"{chip}\",input=\"{input}\""),
                    v as f64,
                );
                found = true;
            }
        }

        for e in &entries {
            let is_pwm = e == "pwm"
                || (e.starts_with("pwm") && e[3..].bytes().all(|b| b.is_ascii_digit()));
            if is_pwm {
                if let Some(v) = read_u64(&format!("{base}/{e}")) {
                    metric(
                        out,
                        ctx,
                        "zoporter_fan_pwm_duty",
                        &format!("chip=\"{chip}\""),
                        v as f64 * 100.0 / 255.0,
                    );
                    found = true;
                }
            }
        }
    }

    if !found {
        for z in list_dir("/sys/class/thermal")
            .iter()
            .filter(|e| e.starts_with("thermal_zone"))
        {
            let base = format!("/sys/class/thermal/{z}");
            let Some(ty) = read_str(&format!("{base}/type")) else {
                continue;
            };
            let sensor = esc(ty.trim());
            if let Some(raw) = read_i64(&format!("{base}/temp")) {
                metric(
                    out,
                    ctx,
                    "zoporter_temperature_celsius",
                    &format!("chip=\"thermal\",input=\"{z}\",label=\"{sensor}\""),
                    raw as f64 / 1000.0,
                );
            }
        }
    }
}
