//! Job schedules over the integer clock (W09 T3): cron, heartbeat and one-shot.
//!
//! The schedule spelling is persisted with the job; this module is the pure
//! boundary that turns a spelling plus the integer clock into a `due_at_us`.
//! Cron is computed on a bounded minute search (no floats, no timezone: epoch
//! minutes are UTC — the calendar mapping is the encoding boundary, documented
//! and tested).

use telos_agent::jobs::{JobClass, JobState};
use telos_agent::types::{Event, EventKind};

/// A parsed schedule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Schedule {
    /// `@every <secs>`: due `<every>` after the last start (or submission).
    Every { every_us: i64 },
    /// `@at <epoch_secs>`: a one-shot fire instant.
    At { at_us: i64 },
    /// A five-field cron expression (minute granularity, UTC).
    Cron(CronExpr),
}

impl Schedule {
    /// Parse the persisted spelling.
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if let Some(rest) = s.strip_prefix("@every ") {
            let secs: i64 = rest
                .trim()
                .parse()
                .map_err(|_| format!("invalid @every duration {rest:?}"))?;
            if secs <= 0 {
                return Err("`@every` MUST be a positive number of seconds".into());
            }
            return Ok(Self::Every {
                every_us: secs * 1_000_000,
            });
        }
        if let Some(rest) = s.strip_prefix("@at ") {
            let secs: i64 = rest
                .trim()
                .parse()
                .map_err(|_| format!("invalid @at instant {rest:?}"))?;
            return Ok(Self::At {
                at_us: secs * 1_000_000,
            });
        }
        Ok(Self::Cron(CronExpr::parse(s)?))
    }

    /// The instant (monotonic µs) at which the job is next due, given its
    /// submission instant and how many times it has started. Pure integer
    /// arithmetic; `None` only when an `@at` instant precedes the base (already
    /// past — due now, reported as the base).
    pub fn due_at_us(&self, base_us: i64, runs: u64, now_us: i64) -> i64 {
        match self {
            Self::At { at_us } => *at_us,
            Self::Every { every_us } => {
                // The first fire is one interval after submission; each start
                // advances the next due by another interval.
                let n = runs as i64 + 1;
                base_us.saturating_add(every_us.saturating_mul(n.max(1)))
            }
            Self::Cron(expr) => {
                let from_minute = (now_us.max(base_us)) / 60_000_000;
                expr.next_after_minute(from_minute - 1) * 60_000_000
            }
        }
    }
}

/// If the latest submission row for `job` carries a sampled triad, its monotonic
/// instant is the schedule base. Absence is unknown, never zero.
pub fn submitted_at_us(events: &[Event], job: &str) -> Option<i64> {
    events.iter().rev().find_map(|e| match &e.kind {
        EventKind::Job(p) if p.job == job && p.op == telos_agent::types::JobOp::Submit => {
            e.triad().map(|t| t.mono_us)
        }
        _ => None,
    })
}

/// True when the job is admissible work (active, scheduling class recognised).
pub fn is_schedulable(class: JobClass, state: JobState) -> bool {
    state == JobState::Pending
        && matches!(
            class,
            JobClass::Cron | JobClass::Heartbeat | JobClass::OneShot
        )
}

// ── Cron ────────────────────────────────────────────────────────────────────

/// One cron field: `*`, `*/step`, `a`, or `a-b`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Any,
    Step { start: u32, step: u32 },
    One(u32),
    Range { lo: u32, hi: u32 },
}

impl Field {
    fn parse(text: &str, lo: u32, hi: u32) -> Result<Self, String> {
        if text == "*" {
            return Ok(Self::Any);
        }
        if let Some(step) = text.strip_prefix("*/") {
            let step: u32 = step
                .parse()
                .map_err(|_| format!("invalid cron step {text:?}"))?;
            if step == 0 {
                return Err("cron step MUST be positive".into());
            }
            return Ok(Self::Step { start: lo, step });
        }
        if let Some((a, b)) = text.split_once('-') {
            let a: u32 = a
                .parse()
                .map_err(|_| format!("invalid cron range {text:?}"))?;
            let b: u32 = b
                .parse()
                .map_err(|_| format!("invalid cron range {text:?}"))?;
            return Ok(Self::Range {
                lo: a.min(b),
                hi: a.max(b),
            });
        }
        let v: u32 = text
            .parse()
            .map_err(|_| format!("invalid cron field {text:?}"))?;
        let _ = (lo, hi);
        Ok(Self::One(v))
    }

    fn matches(self, v: u32) -> bool {
        match self {
            Self::Any => true,
            Self::Step { start, step } => v >= start && (v - start).is_multiple_of(step),
            Self::One(one) => v == one,
            Self::Range { lo, hi } => (lo..=hi).contains(&v),
        }
    }
}

/// A five-field cron expression: `minute hour day-of-month month day-of-week`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CronExpr {
    minute: Field,
    hour: Field,
    dom: Field,
    month: Field,
    dow: Field,
}

/// The bounded search horizon: four years of minutes. A valid expression always
/// matches within it; the bound keeps the scan finite under the Aeneas fragment
/// discipline.
const CRON_HORIZON_MINUTES: i64 = 4 * 366 * 24 * 60;

impl CronExpr {
    pub fn parse(text: &str) -> Result<Self, String> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        if parts.len() != 5 {
            return Err(format!(
                "cron expression MUST have five fields (minute hour dom month dow): {text:?}"
            ));
        }
        Ok(Self {
            minute: Field::parse(parts[0], 0, 59)?,
            hour: Field::parse(parts[1], 0, 23)?,
            dom: Field::parse(parts[2], 1, 31)?,
            month: Field::parse(parts[3], 1, 12)?,
            dow: Field::parse(parts[4], 0, 6)?,
        })
    }

    /// The first matching epoch-minute strictly after `from_minute`.
    pub fn next_after_minute(&self, from_minute: i64) -> i64 {
        let mut t = from_minute.max(-1) + 1;
        let end = t.saturating_add(CRON_HORIZON_MINUTES);
        while t < end {
            if self.matches_minute(t) {
                return t;
            }
            t += 1;
        }
        // An in-range expression always matches; reaching here means the
        // expression never matches (e.g. `0 0 31 2 *`). Fall back to the
        // horizon so the caller can see the refusal as a far-future instant
        // rather than a panic.
        end
    }

    fn matches_minute(&self, minute_epoch: i64) -> bool {
        let minute = minute_epoch.rem_euclid(60) as u32;
        let hour = minute_epoch.div_euclid(60).rem_euclid(24) as u32;
        let days = minute_epoch.div_euclid(1440);
        let (_, month, dom) = civil_from_days(days);
        let dow = (days + 4).rem_euclid(7) as u32; // 1970-01-01 is Thursday (4)
        self.minute.matches(minute)
            && self.hour.matches(hour)
            && self.dom.matches(dom)
            && self.month.matches(month)
            && self.dow.matches(dow)
    }
}

/// Days since the Unix epoch → (year, month, day). Howard Hinnant's integer
/// civil-from-days algorithm; no floats.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_and_at_parse_and_compute_due() {
        let every = Schedule::parse("@every 60").expect("parse");
        assert_eq!(every.due_at_us(1_000, 0, 0), 1_000 + 60_000_000);
        assert_eq!(every.due_at_us(1_000, 1, 0), 1_000 + 120_000_000);
        let at = Schedule::parse("@at 100").expect("parse");
        assert_eq!(at.due_at_us(0, 0, 0), 100_000_000);
        assert!(Schedule::parse("@every 0").is_err());
        assert!(Schedule::parse("not a cron").is_err());
    }

    #[test]
    fn cron_matches_a_known_epoch_minute() {
        // 2021-01-01 00:00 UTC was a Friday (dow=5).
        let minute_epoch = 18_628 * 1440; // 2021-01-01
        let expr = CronExpr::parse("0 0 * * 5").expect("parse");
        assert!(expr.matches_minute(minute_epoch), "Friday midnight matches");
        assert!(!expr.matches_minute(minute_epoch + 1), "00:01 does not");
        // next_after from the previous minute is this minute.
        assert_eq!(expr.next_after_minute(minute_epoch - 1), minute_epoch);
    }

    #[test]
    fn cron_weekday_is_utc_and_stable() {
        // 1970-01-01 (days=0) is a Thursday: `dow=4`.
        let expr = CronExpr::parse("* * * * 4").expect("parse");
        assert!(expr.matches_minute(0));
        let expr = CronExpr::parse("* * * * 0").expect("parse");
        assert!(!expr.matches_minute(0));
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(18_628), (2021, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
    }
}
