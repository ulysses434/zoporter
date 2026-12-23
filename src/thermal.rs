use crate::util::{esc, list_dir, metric, mtype, read_i64, read_str, read_u64, trailing_num, Ctx};

/// sanity: NVMe и некоторые драйверы пишут sentinel 65535000 («нет датчика»)
/// и прочие 0x7fff-мусор. Реалистичный милли-диапазон: -100…+1000 °C.
fn valid_mc(milli: i64) -> bool {
    (-100_000..=1_000_000).contains(&milli)
}

/// Температуры: hwmon — первичный источник (стабильные имена чипов),
/// thermal_zone — fallback для ядер/плат без hwmon-склейки.
pub fn collect(ctx: &Ctx, out: &mut String) {
    mtype(out, "zoporter_temperature_celsius", "gauge");
    mtype(out, "zoporter_temperature_crit_celsius", "gauge");
    mtype(out, "zoporter_temperature_max_celsius", "gauge");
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
            if !valid_mc(raw) {
                continue;
            }
            let mut lbl = format!("chip=\"{chip}\",input=\"{input}\"");
            if let Some(l) = read_str(&format!("{base}/{input}_label")) {
                let l = esc(l.trim());
                if !l.is_empty() {
                    lbl.push_str(&format!(",label=\"{l}\""));
                }
            }
            metric(out, ctx, "zoporter_temperature_celsius", &lbl, raw as f64 / 1000.0);
            // пороги датчика: на них строятся алерты парка, ср. node_hwmon_temp_crit_celsius
            if let Some(c) = read_i64(&format!("{base}/{input}_crit")) {
                if valid_mc(c) {
                metric(out, ctx, "zoporter_temperature_crit_celsius", &lbl, c as f64 / 1000.0);
                }
            }
            if let Some(m) = read_i64(&format!("{base}/{input}_max")) {
                if valid_mc(m) {
                metric(out, ctx, "zoporter_temperature_max_celsius", &lbl, m as f64 / 1000.0);
                }
            }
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

    // thermal_zone — и как fallback (платформы без hwmon-склейки), и как дополнение:
    // node_exporter тоже отдаёт зоны отдельными чипами (thermal_thermal_zoneN).
    {
        for z in list_dir("/sys/class/thermal")
            .iter()
            .filter(|e| e.starts_with("thermal_zone"))
        {
            let base = format!("/sys/class/thermal/{z}");
            let Some(ty) = read_str(&format!("{base}/type")) else {
                continue;
            };
            let sensor = esc(ty.trim());
            let lbl = format!("chip=\"thermal\",input=\"{z}\",label=\"{sensor}\"");
            if let Some(raw) = read_i64(&format!("{base}/temp")) {
                if !valid_mc(raw) {
                    continue;
                }
                metric(out, ctx, "zoporter_temperature_celsius", &lbl, raw as f64 / 1000.0);
                // пассивный trip — практический «критический» порог зоны
                if let Some(c) = read_i64(&format!("{base}/trip_point_0_temp")) {
                    if valid_mc(c) && c > 0 {
                        // trip=0/-INT_MAX во фреймворке означает «выключен»
                    metric(out, ctx, "zoporter_temperature_crit_celsius", &lbl, c as f64 / 1000.0);
                    }
                }
                found = true;
            }
        }
    }
    let _ = found;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinel_filter() {
        assert!(valid_mc(45_000)); // обычный датчик
        assert!(valid_mc(-5_000));
        assert!(valid_mc(99_999)); // hot-зона SBC
        assert!(valid_mc(1_000_000)); // верхняя граница диапазона
        assert!(!valid_mc(65_535_000)); // NVMe-сентинел «нет датчика»
        assert!(!valid_mc(0x7FFF_FFFF));
        assert!(!valid_mc(i64::MIN)); // trip_point «выключен»
        assert!(!valid_mc(-100_001)); // за нижней границей
    }
}
