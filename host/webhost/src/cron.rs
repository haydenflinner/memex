//! Lightweight 5-field UTC cron expression parser & interval scheduler helper.
//!
//! Supports standard 5-field cron (`minute hour dom month dow`) with `*`, `*/n`,
//! `a-b`, `a-b/n`, and comma-separated lists, plus `@minutely`, `@hourly`, `@daily`,
//! `@weekly`, `@monthly`, `@yearly`, and sub-minute intervals `@every <N>ms` /
//! `@every <N>s` / `@every <N>m`.

use std::time::Duration;

/// Parsed schedule trigger for a Nina page scheduled task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CronSchedule {
    /// Fixed interval repeat (e.g. `@every 200ms`, `@every 5s`, `@every 2m`).
    Interval(Duration),
    /// Standard 5-field UTC cron expression (`minute hour dom month dow`).
    Cron {
        minutes: Vec<u8>,
        hours: Vec<u8>,
        days_of_month: Vec<u8>,
        months: Vec<u8>,
        days_of_week: Vec<u8>,
    },
}

/// Decomposed UTC wall-clock minute for cron matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcMinute {
    pub year: i32,
    pub month: u8,       // 1..=12
    pub day: u8,         // 1..=31
    pub hour: u8,        // 0..=23
    pub minute: u8,      // 0..=59
    pub day_of_week: u8, // 0=Sunday..=6=Saturday
    pub epoch_minute: i64,
}

impl UtcMinute {
    pub fn from_unix_secs(secs: i64) -> Self {
        let epoch_minute = secs.div_euclid(60);
        let day_secs = secs.rem_euclid(86_400);
        let hour = (day_secs / 3600) as u8;
        let minute = ((day_secs % 3600) / 60) as u8;

        let days_since_epoch = secs.div_euclid(86_400);
        // 1970-01-01 was Thursday (4).
        let day_of_week = (days_since_epoch + 4).rem_euclid(7) as u8;

        // Howard Hinnant civil-from-days algorithm.
        let z = days_since_epoch + 719_468;
        let era = z.div_euclid(146_097);
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = (yoe as i64) + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
        let year = (if month <= 2 { y + 1 } else { y }) as i32;

        Self {
            year,
            month,
            day,
            hour,
            minute,
            day_of_week,
            epoch_minute,
        }
    }

    pub fn now() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self::from_unix_secs(secs)
    }
}

impl CronSchedule {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.is_empty() {
            return Err("empty cron expression".into());
        }
        let lower = s.to_ascii_lowercase();
        match lower.as_str() {
            "@minutely" => return Self::parse("* * * * *"),
            "@hourly" => return Self::parse("0 * * * *"),
            "@daily" | "@midnight" => return Self::parse("0 0 * * *"),
            "@weekly" => return Self::parse("0 0 * * 0"),
            "@monthly" => return Self::parse("0 0 1 * *"),
            "@yearly" | "@annually" => return Self::parse("0 0 1 1 *"),
            _ => {}
        }
        if let Some(rest) = lower.strip_prefix("@every ") {
            let spec = rest.trim();
            let dur = parse_duration_spec(spec)?;
            if dur.is_zero() {
                return Err("@every duration must be > 0".into());
            }
            return Ok(Self::Interval(dur));
        }

        let fields: Vec<&str> = s.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(format!(
                "cron expression `{s}` must have 5 fields (min hour dom month dow) or @every <dur>"
            ));
        }

        Ok(Self::Cron {
            minutes: parse_field(fields[0], 0, 59)?,
            hours: parse_field(fields[1], 0, 23)?,
            days_of_month: parse_field(fields[2], 1, 31)?,
            months: parse_field(fields[3], 1, 12)?,
            days_of_week: parse_dow_field(fields[4])?,
        })
    }

    /// True if a standard 5-field cron matches `t`.
    pub fn matches_minute(&self, t: UtcMinute) -> bool {
        match self {
            Self::Interval(_) => false,
            Self::Cron {
                minutes,
                hours,
                days_of_month,
                months,
                days_of_week,
            } => {
                minutes.contains(&t.minute)
                    && hours.contains(&t.hour)
                    && days_of_month.contains(&t.day)
                    && months.contains(&t.month)
                    && days_of_week.contains(&t.day_of_week)
            }
        }
    }
}

fn parse_duration_spec(spec: &str) -> Result<Duration, String> {
    if let Some(ms) = spec.strip_suffix("ms") {
        let n: u64 = ms.trim().parse().map_err(|_| format!("bad ms: {spec}"))?;
        return Ok(Duration::from_millis(n));
    }
    if let Some(s) = spec.strip_suffix('s') {
        let n: u64 = s.trim().parse().map_err(|_| format!("bad seconds: {spec}"))?;
        return Ok(Duration::from_secs(n));
    }
    if let Some(m) = spec.strip_suffix('m') {
        let n: u64 = m.trim().parse().map_err(|_| format!("bad minutes: {spec}"))?;
        return Ok(Duration::from_secs(n * 60));
    }
    if let Some(h) = spec.strip_suffix('h') {
        let n: u64 = h.trim().parse().map_err(|_| format!("bad hours: {spec}"))?;
        return Ok(Duration::from_secs(n * 3600));
    }
    Err(format!("unsupported @every duration `{spec}` (use ms, s, m, or h)"))
}

fn parse_dow_field(field: &str) -> Result<Vec<u8>, String> {
    // Allow 7 as Sunday alias, normalizing to 0.
    let vals = parse_field(field, 0, 7)?;
    let mut norm: Vec<u8> = vals.into_iter().map(|v| if v == 7 { 0 } else { v }).collect();
    norm.sort_unstable();
    norm.dedup();
    Ok(norm)
}

fn parse_field(field: &str, min: u8, max: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for part in field.split(',') {
        let part = part.trim();
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => {
                let st: u8 = s
                    .parse()
                    .map_err(|_| format!("invalid cron step `{s}` in `{field}`"))?;
                if st == 0 {
                    return Err(format!("cron step cannot be 0 in `{field}`"));
                }
                (r, st)
            }
            None => (part, 1),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let sa: u8 = a
                .parse()
                .map_err(|_| format!("invalid cron range start `{a}`"))?;
            let sb: u8 = b
                .parse()
                .map_err(|_| format!("invalid cron range end `{b}`"))?;
            if sa < min || sb > max || sa > sb {
                return Err(format!("cron range `{range_part}` out of bounds {min}..={max}"));
            }
            (sa, sb)
        } else {
            let v: u8 = range_part
                .parse()
                .map_err(|_| format!("invalid cron number `{range_part}`"))?;
            if v < min || v > max {
                return Err(format!("cron value {v} out of bounds {min}..={max}"));
            }
            if step == 1 {
                (v, v)
            } else {
                (v, max)
            }
        };
        let mut cur = start;
        while cur <= end {
            out.push(cur);
            cur = match cur.checked_add(step) {
                Some(n) => n,
                None => break,
            };
        }
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() {
        return Err(format!("cron field `{field}` matched no values"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_matches_cron_and_intervals() {
        let every_5 = CronSchedule::parse("*/5 * * * *").unwrap();
        let t0 = UtcMinute::from_unix_secs(0); // 1970-01-01 00:00 Thu
        assert_eq!(t0.year, 1970);
        assert_eq!(t0.month, 1);
        assert_eq!(t0.day, 1);
        assert_eq!(t0.day_of_week, 4);
        assert!(every_5.matches_minute(t0));
        assert!(!every_5.matches_minute(UtcMinute::from_unix_secs(60)));
        assert!(every_5.matches_minute(UtcMinute::from_unix_secs(300)));

        let iv = CronSchedule::parse("@every 50ms").unwrap();
        assert_eq!(iv, CronSchedule::Interval(Duration::from_millis(50)));
    }
}
