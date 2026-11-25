//! Days as numbers: days since 1970-01-01, the calendar date they are, and a window of them at an
//! offset from UTC.

/// A day's milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// The day `ms` falls on at `offset_min` minutes east of UTC.
pub fn day_of(ms: u64, offset_min: i32) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX).saturating_add(offset_min as i64 * 60_000).div_euclid(DAY_MS)
}

/// `YYYY-MM-DD` of a day.
pub fn date(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The day a `YYYY-MM-DD` names.
pub fn parse(text: &str) -> Option<i64> {
    let mut parts = text.splitn(3, '-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if text.len() != 10 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let day = from_civil(y, m, d);
    (civil(day) == (y, m, d)).then_some(day)
}

/// The last `days` days at `offset_min`, today among them: the first one's start in ms since the
/// epoch, and each one's date, oldest first.
pub fn window(days: u32, offset_min: i32, now_ms: u64) -> (u64, Vec<String>) {
    let today = day_of(now_ms, offset_min);
    let first = today - (days.max(1) as i64 - 1);
    let since = first * DAY_MS - offset_min as i64 * 60_000;
    (since.max(0) as u64, (first..=today).map(date).collect())
}

/// The calendar date of a day (Howard Hinnant's `civil_from_days`).
fn civil(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_both_ways() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(20_416), "2025-11-24");
        for day in [-1, 0, 59, 60, 365, 10_957, 20_416, 47_482] {
            assert_eq!(parse(&date(day)), Some(day), "{day}");
        }
        assert_eq!(parse("2024-02-29"), Some(19_782));
        for bad in ["2023-02-29", "2024-13-01", "2024-1-01", "x", "2024-01-01.jsonl"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_starts_at_local_midnight() {
        // 2025-11-24 01:30 UTC is still the 23rd eight hours west of it.
        let now = (20_416 * DAY_MS + 90 * 60_000) as u64;
        let (since, days) = window(2, -480, now);
        assert_eq!(days, ["2025-11-22", "2025-11-23"]);
        assert_eq!(since as i64, 20_415 * DAY_MS - DAY_MS + 8 * 3_600_000);
        let (since, days) = window(1, 540, now);
        assert_eq!(days, ["2025-11-24"]);
        assert_eq!(since as i64, 20_416 * DAY_MS - 9 * 3_600_000);
        assert_eq!(day_of(since, 540), 20_416);
        assert_eq!(day_of(since - 1, 540), 20_415);
    }
}
