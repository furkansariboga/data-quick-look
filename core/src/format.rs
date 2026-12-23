//! Dates and times as text, without a time zone database.

/// Days since 1970-01-01 to year, month and day (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

pub fn date(days: i64) -> String {
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `units` of a second since midnight.
pub fn time(value: i64, units: i64) -> String {
    let (seconds, rest) = (value.div_euclid(units), value.rem_euclid(units));
    let mut out = format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if rest != 0 {
        let digits = units.ilog10() as usize;
        out.push_str(format!(".{rest:0digits$}").trim_end_matches('0'));
    }
    out
}

/// `units` of a second since 1970.
pub fn timestamp(value: i64, units: i64, utc: bool) -> String {
    let day = units * 86_400;
    let zone = if utc { "Z" } else { "" };
    format!("{} {}{zone}", date(value.div_euclid(day)), time(value.rem_euclid(day), units))
}
