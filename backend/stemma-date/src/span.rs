/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The stretch of time a date covers, for searching.
//!
//! Searching asks "does this date overlap 1850-1860?", so every date is
//! reduced to a pair of [`Bound`]s, a start and an end, at day precision.
//! Times of day and time zones are ignored: a search never needs them, and
//! keeping them would make a date stored in one zone miss a search in
//! another.
//!
//! [`Bound::sort_key`] turns a bound into a string that sorts the same way
//! the bound does, so the database can compare and index plain strings.

use crate::{DateOrDateRange, DateRange, DateRepr, Duration, Instant, RecurringDate, SimpleDate};

/// The smallest and largest years a bound can hold, so that the sort key
/// always fits its seven digits.
pub const MIN_YEAR: i32 = -999_999;
pub const MAX_YEAR: i32 = 8_999_999;

/// A calendar day. `year` follows this crate: there is no year 0 and BCE
/// years are negative, so 1 BCE is `-1`, directly before 1 CE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// One end of a span. The derived order is the order in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bound {
    MinusInfinity,
    At(Day),
    PlusInfinity,
}

impl Bound {
    /// `D` followed by the year plus 1,000,000 as seven digits, then
    /// `-MM-DD`. Two keys compare as strings exactly as their bounds compare
    /// in time. Minus infinity is `D0000000-00-00` and plus infinity
    /// `D9999999-99-99`.
    pub fn sort_key(&self) -> String {
        match self {
            Bound::MinusInfinity => "D0000000-00-00".to_string(),
            Bound::PlusInfinity => "D9999999-99-99".to_string(),
            Bound::At(d) => format!(
                "D{:07}-{:02}-{:02}",
                d.year.clamp(MIN_YEAR, MAX_YEAR) as i64 + 1_000_000,
                d.month,
                d.day
            ),
        }
    }
}

/// The start and end of what `date` covers, or `None` when nothing is known
/// about when it was.
///
/// * A single date covers its whole precision: "1900" is all of 1900,
///   "March 1900" all of that March.
/// * An approximate date widens each of its ends by `approx_years`.
/// * "before X" runs from minus infinity, "since X" to plus infinity.
/// * A range with an unknown end is open at that end ("1900 to ?" behaves
///   as "since 1900"); with both ends unknown it covers nothing.
/// * A start plus a duration runs from the start to the start plus the
///   duration.
/// * A recurring date runs from its first occurrence's start to its last
///   occurrence's end, or to plus infinity when it repeats forever.
pub fn span(date: &DateRepr, approx_years: u32) -> Option<(Bound, Bound)> {
    match date {
        DateRepr::Simple(d) => simple(d, approx_years),
        DateRepr::Range(r) => range(r, approx_years),
        DateRepr::Recurring(r) => recurring(r, approx_years),
    }
}

fn simple(d: &SimpleDate, approx: u32) -> Option<(Bound, Bound)> {
    match d {
        SimpleDate::Unknown => None,
        SimpleDate::Instant(i) => {
            let (start, end) = instant(i, approx);
            Some((Bound::At(start), Bound::At(end)))
        }
    }
}

fn instant(i: &Instant, approx: u32) -> (Day, Day) {
    let year = i.year.clamp(MIN_YEAR, MAX_YEAR);
    let (start, end) = match (i.month, i.day) {
        (Some(m), Some(d)) => (Day { year, month: m, day: d }, Day { year, month: m, day: d }),
        (Some(m), None) => (
            Day { year, month: m, day: 1 },
            Day { year, month: m, day: month_length(year, m) },
        ),
        _ => (Day { year, month: 1, day: 1 }, Day { year, month: 12, day: 31 }),
    };
    if i.approximate && approx > 0 {
        (add_years(start, -(approx as i64)), add_years(end, approx as i64))
    } else {
        (start, end)
    }
}

fn start_of(d: &SimpleDate, approx: u32) -> Option<Bound> {
    simple(d, approx).map(|(s, _)| s)
}

fn end_of(d: &SimpleDate, approx: u32) -> Option<Bound> {
    simple(d, approx).map(|(_, e)| e)
}

fn range(r: &DateRange, approx: u32) -> Option<(Bound, Bound)> {
    match r {
        DateRange::Closed { start, end } => {
            let s = start_of(start, approx);
            let e = end_of(end, approx);
            match (s, e) {
                (None, None) => None,
                (s, e) => Some((s.unwrap_or(Bound::MinusInfinity), e.unwrap_or(Bound::PlusInfinity))),
            }
        }
        DateRange::ClosedWithDuration { start, duration } => {
            let (s, e) = simple(start, approx)?;
            Some((s, add_duration(e, duration)))
        }
        DateRange::OpenEndedBefore { end } => Some((Bound::MinusInfinity, end_of(end, approx)?)),
        DateRange::OpenEndedAfter { start } => Some((start_of(start, approx)?, Bound::PlusInfinity)),
    }
}

fn recurring(r: &RecurringDate, approx: u32) -> Option<(Bound, Bound)> {
    let (start, end) = match &r.anchor {
        DateOrDateRange::Date(d) => simple(d, approx)?,
        DateOrDateRange::DateRange(d) => range(d, approx)?,
    };
    match r.count {
        Some(0) => None,
        Some(n) => {
            let mut last = end;
            for _ in 1..n.min(100_000) {
                let next = add_duration(last, &r.interval);
                if next == last {
                    break;
                }
                last = next;
            }
            Some((start, last))
        }
        None => Some((start, Bound::PlusInfinity)),
    }
}

fn add_duration(b: Bound, d: &Duration) -> Bound {
    let Bound::At(day) = b else { return b };
    let mut day = add_months(day, d.years.unwrap_or(0) as i64 * 12 + d.months.unwrap_or(0) as i64);
    let seconds = d.hours.unwrap_or(0) as i64 * 3600 + d.minutes.unwrap_or(0) as i64 * 60 + d.seconds.unwrap_or(0) as i64;
    let days = d.days.unwrap_or(0) as i64 + (seconds + 86_399) / 86_400;
    day = add_days(day, days);
    if day.year >= MAX_YEAR {
        Bound::PlusInfinity
    } else {
        Bound::At(day)
    }
}

fn astronomical(year: i32) -> i64 {
    if year < 0 { year as i64 + 1 } else { year as i64 }
}

fn from_astronomical(year: i64) -> i32 {
    let y = if year <= 0 { year - 1 } else { year };
    y.clamp(MIN_YEAR as i64, MAX_YEAR as i64) as i32
}

fn is_leap(year: i32) -> bool {
    let y = astronomical(year);
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn month_length(year: i32, month: u8) -> u8 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn add_years(d: Day, years: i64) -> Day {
    add_months(d, years * 12)
}

fn add_months(d: Day, months: i64) -> Day {
    let index = astronomical(d.year) * 12 + (d.month as i64 - 1) + months;
    let year = from_astronomical(index.div_euclid(12));
    let month = (index.rem_euclid(12) + 1) as u8;
    let day = d.day.min(month_length(year, month));
    Day { year, month, day }
}

fn days_from_civil(d: Day) -> i64 {
    let y = astronomical(d.year) - if d.month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = d.month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d.day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe
}

fn civil_from_days(z: i64) -> Day {
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let y = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    Day { year: from_astronomical(y), month, day }
}

fn add_days(d: Day, days: i64) -> Day {
    if days == 0 {
        return d;
    }
    civil_from_days(days_from_civil(d) + days)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Encodable;

    fn d(s: &str) -> DateRepr {
        DateRepr::decode(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    fn at(year: i32, month: u8, day: u8) -> Bound {
        Bound::At(Day { year, month, day })
    }

    fn sp(s: &str) -> Option<(Bound, Bound)> {
        span(&d(s), 10)
    }

    #[test]
    fn an_instant_covers_its_precision() {
        assert_eq!(sp("+1900"), Some((at(1900, 1, 1), at(1900, 12, 31))));
        assert_eq!(sp("+1900-02"), Some((at(1900, 2, 1), at(1900, 2, 28))));
        assert_eq!(sp("+2000-02"), Some((at(2000, 2, 1), at(2000, 2, 29))));
        assert_eq!(sp("+1900-03-21"), Some((at(1900, 3, 21), at(1900, 3, 21))));
        assert_eq!(sp("+1900-03-21T10:00:00Z"), Some((at(1900, 3, 21), at(1900, 3, 21))));
    }

    #[test]
    fn approximation_widens_both_ends() {
        assert_eq!(sp("A+1855"), Some((at(1845, 1, 1), at(1865, 12, 31))));
        assert_eq!(span(&d("A+1855"), 5), Some((at(1850, 1, 1), at(1860, 12, 31))));
        assert_eq!(span(&d("A+1855"), 0), Some((at(1855, 1, 1), at(1855, 12, 31))));
        assert_eq!(sp("+1850/A+1860"), Some((at(1850, 1, 1), at(1870, 12, 31))));
    }

    #[test]
    fn approximation_crosses_the_era_boundary_without_a_year_zero() {
        assert_eq!(span(&d("A+0003"), 5), Some((at(-3, 1, 1), at(8, 12, 31))));
        assert_eq!(span(&d("A-0001"), 1), Some((at(-2, 1, 1), at(1, 12, 31))));
    }

    #[test]
    fn open_and_unknown_ends() {
        assert_eq!(sp("/+1900"), Some((Bound::MinusInfinity, at(1900, 12, 31))));
        assert_eq!(sp("+1900/"), Some((at(1900, 1, 1), Bound::PlusInfinity)));
        assert_eq!(sp("+1900/?"), Some((at(1900, 1, 1), Bound::PlusInfinity)));
        assert_eq!(sp("?/+1900"), Some((Bound::MinusInfinity, at(1900, 12, 31))));
        assert_eq!(sp("?/?"), None);
        assert_eq!(sp("?"), None);
        assert_eq!(sp("+1900/+1910"), Some((at(1900, 1, 1), at(1910, 12, 31))));
    }

    #[test]
    fn durations_extend_the_start() {
        assert_eq!(sp("+1900-01-31/P1M"), Some((at(1900, 1, 31), at(1900, 2, 28))));
        assert_eq!(sp("+1900/P5Y"), Some((at(1900, 1, 1), at(1905, 12, 31))));
        assert_eq!(sp("+1900-12-31/P1D"), Some((at(1900, 12, 31), at(1901, 1, 1))));
        assert_eq!(sp("+1900-12-31/PT1H"), Some((at(1900, 12, 31), at(1901, 1, 1))));
        assert_eq!(sp("?/P1Y"), None);
    }

    #[test]
    fn recurring_dates_run_to_their_last_occurrence() {
        assert_eq!(sp("R3/+1900-06/P1Y"), Some((at(1900, 6, 1), at(1902, 6, 30))));
        assert_eq!(sp("R/+1900-06/P1Y"), Some((at(1900, 6, 1), Bound::PlusInfinity)));
        assert_eq!(sp("R1/+1900/P1Y"), Some((at(1900, 1, 1), at(1900, 12, 31))));
        assert_eq!(sp("R2/+1900-11/+1901-04/P1Y"), Some((at(1900, 11, 1), at(1902, 4, 30))));
    }

    #[test]
    fn sort_keys_sort_like_time() {
        assert_eq!(at(-100, 1, 1).sort_key(), "D0999900-01-01");
        assert_eq!(at(1900, 3, 21).sort_key(), "D1001900-03-21");
        assert_eq!(Bound::MinusInfinity.sort_key(), "D0000000-00-00");
        assert_eq!(Bound::PlusInfinity.sort_key(), "D9999999-99-99");
        let ordered = [
            Bound::MinusInfinity,
            at(-5000, 1, 1),
            at(-100, 12, 31),
            at(-1, 12, 31),
            at(1, 1, 1),
            at(999, 12, 31),
            at(1900, 1, 1),
            at(1900, 1, 2),
            at(1900, 10, 1),
            at(2026, 12, 11),
            Bound::PlusInfinity,
        ];
        for w in ordered.windows(2) {
            assert!(w[0] < w[1], "{:?} < {:?}", w[0], w[1]);
            assert!(w[0].sort_key() < w[1].sort_key(), "{} < {}", w[0].sort_key(), w[1].sort_key());
        }
    }

    #[test]
    fn day_arithmetic_round_trips() {
        for (y, m, dd) in [(1900, 1, 1), (2000, 2, 29), (-1, 12, 31), (1, 1, 1), (-4713, 11, 24)] {
            let day = Day { year: y, month: m, day: dd };
            assert_eq!(civil_from_days(days_from_civil(day)), day);
        }
        assert_eq!(add_days(Day { year: -1, month: 12, day: 31 }, 1), Day { year: 1, month: 1, day: 1 });
        assert_eq!(add_months(Day { year: 1, month: 1, day: 15 }, -1), Day { year: -1, month: 12, day: 15 });
    }
}