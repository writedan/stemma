/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Dates in English words ("21 March 1900", "about 1855", "1900 to 1910").
//!
//! Lives here rather than in the server so plugins built for WASM can show
//! dates the same way the host does.

use crate::{DateOrDateRange, DateRange, DateRepr, Duration, Instant, RecurringDate, SimpleDate};

pub const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// Writes a date in words: "21 March 1900", "about 1855", "1900 to 1910",
/// "before 1900", "since 1900".
pub fn format(d: &DateRepr) -> String {
    match d {
        DateRepr::Simple(s) => simple_words(s),
        DateRepr::Range(r) => range_words(r),
        DateRepr::Recurring(r) => recurring_words(r),
    }
}

fn simple_words(s: &SimpleDate) -> String {
    match s {
        SimpleDate::Unknown => "unknown".to_string(),
        SimpleDate::Instant(i) => instant_words(i),
    }
}

fn instant_words(i: &Instant) -> String {
    let mut out = String::new();
    if i.approximate {
        out.push_str("about ");
    }
    if let Some(d) = i.day {
        out.push_str(&format!("{d} "));
    }
    if let Some(m) = i.month {
        out.push_str(MONTHS[(m.clamp(1, 12) - 1) as usize]);
        out.push(' ');
    }
    if i.year < 0 {
        out.push_str(&format!("{} BC", -i.year));
    } else {
        out.push_str(&i.year.to_string());
    }
    if let (Some(h), Some(m)) = (i.hour, i.minute) {
        out.push_str(&format!(" at {h:02}:{m:02}"));
    }
    out
}

fn end_words(s: &SimpleDate) -> String {
    match s {
        SimpleDate::Unknown => "?".to_string(),
        other => simple_words(other),
    }
}

fn range_words(r: &DateRange) -> String {
    match r {
        DateRange::Closed { start, end } => match (start, end) {
            (SimpleDate::Unknown, SimpleDate::Unknown) => "unknown".to_string(),
            _ => format!("{} to {}", end_words(start), end_words(end)),
        },
        DateRange::ClosedWithDuration { start, duration } => {
            format!("{} for {}", simple_words(start), duration_words(duration))
        }
        DateRange::OpenEndedBefore { end } => format!("before {}", simple_words(end)),
        DateRange::OpenEndedAfter { start } => format!("since {}", simple_words(start)),
    }
}

fn recurring_words(r: &RecurringDate) -> String {
    let anchor = match &r.anchor {
        DateOrDateRange::Date(d) => simple_words(d),
        DateOrDateRange::DateRange(d) => range_words(d),
    };
    let mut out = format!("{anchor}, every {}", duration_words(&r.interval));
    if let Some(n) = r.count {
        out.push_str(&format!(", {n} time{}", if n == 1 { "" } else { "s" }));
    }
    out
}

fn duration_words(d: &Duration) -> String {
    let parts = [
        (d.years, "year"),
        (d.months, "month"),
        (d.days, "day"),
        (d.hours, "hour"),
        (d.minutes, "minute"),
        (d.seconds, "second"),
    ];
    let words: Vec<String> = parts
        .iter()
        .filter_map(|(n, unit)| n.map(|n| format!("{n} {unit}{}", if n == 1 { "" } else { "s" })))
        .collect();
    if words.is_empty() {
        "no time".to_string()
    } else {
        words.join(" ")
    }
}
