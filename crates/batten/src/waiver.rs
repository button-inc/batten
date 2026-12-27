//! The repository's one answer to "what is a date in committed config":
//! [`Date`] and [`today`].
//!
//! THE DATED WAIVER IS REMOVED (CLOUD-2973). A waived gate is a dead gate, and
//! no date decides a verdict: the code does not get better or worse on a day.
//! What stays is the calendar type that baselines, secrets and the gap log use
//! to read the dates they record, which decide nothing.

use std::time::UNIX_EPOCH;

use anyhow::Result;

use crate::error::UsageError;

/// A calendar date, to the day.
///
/// Field order **is** the comparison order, so the derived [`Ord`] is calendar
/// order and "has this lapsed" is `expires < today` rather than any arithmetic.
/// A day is the finest granularity a config author can honestly write and the
/// coarsest that still lapses, which is why there is no time-of-day here: an
/// expiry accurate to the second would imply a precision the author does not
/// have and would make the verdict depend on when in the day CI ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    /// The proleptic Gregorian year.
    pub year: u64,
    /// The month, 1–12.
    pub month: u64,
    /// The day of the month, 1–31, validated against the month and the year.
    pub day: u64,
}

/// Days in `month` of `year`, Gregorian.
///
/// `u64` throughout, matching [`Date`]'s fields: the epoch conversion below is
/// `u64` arithmetic, and a narrower field would put a truncating cast on the one
/// path that mints a date from a clock.
const fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        // The full Gregorian rule, not the four-year approximation: 1900 was not
        // a leap year and 2000 was, and a parser that accepted 1900-02-29 would
        // accept an expiry that never arrives.
        _ => {
            if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) {
                29
            } else {
                28
            }
        }
    }
}

impl Date {
    /// Parse `YYYY-MM-DD`.
    ///
    /// Strict about width as well as range: `2026-8-1` is refused rather than
    /// silently accepted, because the only reason to admit a second spelling is
    /// to make two configs that mean the same thing look different.
    ///
    /// A longer string whose prefix is a date — an RFC 3339 timestamp — is
    /// refused too. An expiry is a day, and quietly discarding a time the author
    /// wrote would make the config say something Batten did not read.
    ///
    /// # Errors
    ///
    /// Returns a [`UsageError`] (→ exit `1`) for anything that is not exactly a
    /// well-formed calendar date. Never a silent skip: an unparseable expiry that
    /// loaded clean would be a waiver with no expiry at all.
    pub fn parse(text: &str) -> Result<Date> {
        let bad = || UsageError::raise(format!("invalid date {text:?}: expected YYYY-MM-DD"));
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(bad());
        }
        let number = |from: usize, to: usize| -> Result<u64> {
            text.get(from..to)
                .filter(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
                .and_then(|part| part.parse().ok())
                .ok_or_else(bad)
        };
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return Err(bad());
        }
        Ok(Date { year, month, day })
    }

    /// The date of an instant given as seconds since the Unix epoch, UTC.
    ///
    /// [`crate::clock::civil`]'s reading as a `Date`: the one civil-from-days
    /// conversion in the tree, which the receipt timestamp formatter reads too.
    #[must_use]
    pub fn from_unix_seconds(seconds: u64) -> Date {
        let (year, month, day) = crate::clock::civil(seconds);
        Date { year, month, day }
    }

    /// The canonical `YYYY-MM-DD` spelling — the one [`Date::parse`] accepts.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// The one clock read in this module, at the boundary rather than the predicate.
///
/// Everything that decides anything takes a [`Date`]; this exists so a run can
/// obtain today's. Mirrors [`crate::output::resolve`] standing in front of
/// `resolve_with`: the ambient fact is fetched once, at the edge, and threaded
/// in as data.
///
/// # Errors
///
/// Returns an internal error (→ exit `3`) if the system clock is before the Unix
/// epoch. Not a silent fallback: a machine whose clock says 1969 would otherwise
/// have every waiver in the file read as live forever.
pub fn today(clock: &batten_ambient::clock::Clock) -> Result<Date> {
    let since = clock.wall().duration_since(UNIX_EPOCH)?;
    Ok(Date::from_unix_seconds(since.as_secs()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// TODAY IS THE RUN CLOCK'S DATE (CLOUD-2904 AU30): a waiver's and a
    /// secret custody's expiry are judged against the run's clock, so a case
    /// can stand on any day.
    ///
    /// Fails by: the host's wall clock read instead (today's date).
    #[test]
    fn today_is_the_run_clocks_date() {
        let clock = batten_ambient::clock::Clock::fake_at(
            UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000),
        );
        assert_eq!(super::today(&clock).unwrap().text(), "2001-09-09");
    }

    #[test]
    fn the_parser_round_trips_every_date_the_formatter_emits() {
        // Swept over the epoch-derived constructor, which is the one production
        // path that mints a `Date` without going through the parser — so this
        // pairs the two directions rather than testing the parser against itself.
        // Exhaustive over every day from 1970 to 2120 rather than sampled: a
        // sampled stride is how a leap-day or century-boundary bug survives, and
        // 55,000 parses cost nothing.
        for day in 0_u64..55_000 {
            let date = Date::from_unix_seconds(day * 86_400);
            assert_eq!(Date::parse(&date.text()).unwrap(), date, "day {day}");
        }
        // And the anchors, against hand-computed answers.
        assert_eq!(Date::from_unix_seconds(0).text(), "1970-01-01");
        assert_eq!(Date::from_unix_seconds(86_399).text(), "1970-01-01");
        assert_eq!(Date::from_unix_seconds(86_400).text(), "1970-01-02");
        // 2000-02-29 exists; 1900-02-29 did not, which is the century rule.
        assert_eq!(Date::from_unix_seconds(951_782_400).text(), "2000-02-29");
    }

    #[test]
    fn dates_order_as_a_calendar() {
        let dates = [
            Date::parse("2025-12-31").unwrap(),
            Date::parse("2026-01-01").unwrap(),
            Date::parse("2026-01-02").unwrap(),
            Date::parse("2026-02-01").unwrap(),
        ];
        for pair in dates.windows(2) {
            assert!(pair[0] < pair[1], "{pair:?} must be in calendar order");
        }
    }

    /// Fails by: a date admitted with either separator wrong, or with a day of
    /// zero or past its month's end.
    #[test]
    fn every_malformed_separator_and_impossible_day_is_refused() {
        for bad in ["2026/08-10", "2026-08/10", "2026-01-00", "2026-02-30"] {
            assert!(Date::parse(bad).is_err(), "{bad}");
        }
    }
}
