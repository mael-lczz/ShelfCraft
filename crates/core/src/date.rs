//! Dates locales, en secondes depuis le 1er janvier 1970, sans fuseau : celles de l'appareil photo.

/// Jours depuis 1970 (calendrier grégorien).
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Année, mois, jour.
pub fn civil(secs: i64) -> (i64, i64, i64) {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// « 2026:12:13 03:03:32 » (EXIF), « 2026-12-13T03:03:32 » ou « 2026-12-13 ».
pub fn parse(s: &str) -> Option<i64> {
    let b = s.trim().as_bytes();
    let num = |a: usize, n: usize| -> Option<i64> {
        let t = b.get(a..a + n)?;
        t.iter().all(u8::is_ascii_digit).then(|| t.iter().fold(0, |v, c| v * 10 + (*c - b'0') as i64))
    };
    let (y, m, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    if y == 0 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let t = match (num(11, 2), num(14, 2)) {
        (Some(h), Some(mi)) if h < 24 && mi < 60 => h * 3600 + mi * 60 + num(17, 2).filter(|s| *s < 61).unwrap_or(0),
        _ => 0,
    };
    Some(days(y, m, d) * 86_400 + t)
}

/// « 2026-12-13 ».
pub fn iso_day(secs: i64) -> String {
    let (y, m, d) = civil(secs);
    format!("{y:04}-{m:02}-{d:02}")
}

/// « 2026-12-13T03:03:32 ».
pub fn iso(secs: i64) -> String {
    let t = secs.rem_euclid(86_400);
    format!("{}T{:02}:{:02}:{:02}", iso_day(secs), t / 3600, t / 60 % 60, t % 60)
}

/// Date affichée : jour d'abord en français.
pub fn show(secs: i64, time: bool) -> String {
    let (y, m, d) = civil(secs);
    let t = secs.rem_euclid(86_400);
    let day = if crate::i18n::ui() == crate::Lang::FR { format!("{d:02}/{m:02}/{y}") } else { format!("{y}-{m:02}-{d:02}") };
    if time { format!("{day} {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { day }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        assert_eq!(parse("1970:01:01 00:00:00"), Some(0));
        for s in ["2026-12-13T03:03:32", "2024-02-29T23:59:59", "1999-12-31T00:00:01", "2000-03-01T12:00:00"] {
            assert_eq!(iso(parse(s).unwrap()), s);
        }
        assert_eq!(parse("0000:00:00 00:00:00"), None);
        assert_eq!(parse("    :  :     :  :  "), None);
        assert_eq!(parse("2026-12-13"), Some(days(2026, 12, 13) * 86_400));
    }
}
