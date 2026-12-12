/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Reading and writing dates the way people type them, in English.
//!
//! Stored dates use the stemma-date encoding (`+1900-03-21`, `A+1855`,
//! `+1900/+1910`, ...), which nobody should have to type. This module turns
//! "21 March 1900", "about 1855" or "between 1900 and 1910" into that
//! encoding, and turns the encoding back into words. Other languages can be
//! added behind the `locale` parameter later.

use super::ParseError;
use stemma_date::{
    DateOrDateRange, DateRange, DateRepr, Duration, Instant, RecurringDate, SimpleDate,
};

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

const APPROX: &[&str] = &[
    "c", "c.", "ca", "ca.", "cca", "circa", "about", "abt", "abt.", "approx", "approx.", "approximately",
    "around", "roughly", "~",
];

fn month_from_word(w: &str) -> Option<u8> {
    let w = w.trim_end_matches('.').to_lowercase();
    if w.len() < 3 {
        return None;
    }
    if w == "sept" {
        return Some(9);
    }
    MONTHS
        .iter()
        .position(|m| {
            let m = m.to_lowercase();
            m == w || (w.len() == 3 && m.starts_with(&w))
        })
        .map(|i| i as u8 + 1)
}

/// Parses English date text into a [`DateRepr`]. The stemma-date encoding
/// itself is accepted too.
pub fn parse(input: &str) -> Result<DateRepr, ParseError> {
    let text = input.trim();
    let offset = input.len() - input.trim_start().len();
    if text.is_empty() {
        return Err(ParseError::new("Please type a date, such as 1900 or 21 March 1900.", None));
    }
    if looks_encoded(text) {
        if let Ok(d) = DateRepr::decode_verified(text) {
            return Ok(d);
        }
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return Err(ParseError::new(
            format!("\"{text}\" doesn't look like a date. Try something like 21 March 1900, March 1900 or 1900."),
            Some((offset, offset + text.len())),
        ));
    }
    let at = |start: usize, end: usize| (offset + start, offset + end);

    if let Some(rest) = strip_word(&lower, "between") {
        let rest_start = text.len() - rest.len();
        let Some(i) = find_word(rest, "and") else {
            return Err(ParseError::new(
                "After \"between\", please give two dates joined by \"and\", like \"between 1900 and 1910\".",
                Some(at(0, text.len())),
            ));
        };
        let a = &text[rest_start..rest_start + i];
        let b_start = rest_start + i + 3;
        let b = &text[b_start..];
        return Ok(DateRepr::Range(DateRange::Closed {
            start: simple(a, offset + rest_start)?,
            end: simple(b, offset + b_start)?,
        }));
    }

    for sep in [" to ", " until ", " till ", " – ", " — ", " - "] {
        if let Some(i) = lower.find(sep) {
            let first = &lower[..i];
            let (a_start, a_text) = match strip_word(first, "from") {
                Some(r) => (first.len() - r.len(), &text[first.len() - r.len()..i]),
                None => (0, &text[..i]),
            };
            let b_start = i + sep.len();
            return Ok(DateRepr::Range(DateRange::Closed {
                start: simple(a_text, offset + a_start)?,
                end: simple(&text[b_start..], offset + b_start)?,
            }));
        }
    }

    for word in ["before", "bef", "bef.", "by"] {
        if let Some(rest) = strip_word(&lower, word) {
            let start = text.len() - rest.len();
            return Ok(DateRepr::Range(DateRange::OpenEndedBefore {
                end: simple(&text[start..], offset + start)?,
            }));
        }
    }
    for word in ["after", "aft", "aft.", "since", "from"] {
        if let Some(rest) = strip_word(&lower, word) {
            let start = text.len() - rest.len();
            return Ok(DateRepr::Range(DateRange::OpenEndedAfter {
                start: simple(&text[start..], offset + start)?,
            }));
        }
    }

    Ok(DateRepr::Simple(simple(text, offset)?))
}

fn looks_encoded(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some('+') | Some('/') | Some('?') => true,
        Some('-') => chars.next().is_some_and(|c| c.is_ascii_digit()),
        Some('A') => matches!(chars.next(), Some('+') | Some('-')),
        Some('R') => matches!(chars.next(), Some('/') | Some('0'..='9')),
        _ => false,
    }
}

fn strip_word<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(word)?;
    if rest.starts_with(char::is_whitespace) {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn find_word(s: &str, word: &str) -> Option<usize> {
    let lower = s.to_lowercase();
    let needle = format!(" {word} ");
    lower.find(&needle).map(|i| i + 1)
}

/// One date such as "about 21 March 1900", "March 1900", "1900", "100 BC"
/// or "?". `base` is where `text` starts in the original input, for error
/// positions.
fn simple(text: &str, base: usize) -> Result<SimpleDate, ParseError> {
    let trimmed = text.trim();
    let lead = text.len() - text.trim_start().len();
    let span = Some((base + lead, base + lead + trimmed.len()));
    let lower = trimmed.to_lowercase();
    if lower.is_empty() {
        return Err(ParseError::new("A date is missing here.", span));
    }
    if lower == "?" || lower == "unknown" || lower == "not known" {
        return Ok(SimpleDate::Unknown);
    }

    let mut words: Vec<String> = lower
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();

    let mut approximate = false;
    if let Some(first) = words.first() {
        if APPROX.contains(&first.as_str()) {
            approximate = true;
            words.remove(0);
        } else if let Some(rest) = first.strip_prefix("c.").or_else(|| first.strip_prefix('~')) {
            if !rest.is_empty() {
                approximate = true;
                words[0] = rest.to_string();
            }
        }
    }

    let mut negative = false;
    words.retain(|w| match w.trim_end_matches('.').replace('.', "").as_str() {
        "bc" | "bce" => {
            negative = true;
            false
        }
        "ad" | "ce" => false,
        _ => true,
    });

    let not_a_date = || {
        ParseError::new(
            format!("\"{trimmed}\" doesn't look like a date. Try something like 21 March 1900, March 1900 or 1900."),
            span,
        )
    };

    let (year, month, day) = match words.as_slice() {
        [y] if y.contains('-') && !y.starts_with('-') => {
            let parts: Vec<&str> = y.split('-').collect();
            match parts.as_slice() {
                [y, m] => (number(y).ok_or_else(not_a_date)?, Some(number(m).ok_or_else(not_a_date)?), None),
                [y, m, d] => (
                    number(y).ok_or_else(not_a_date)?,
                    Some(number(m).ok_or_else(not_a_date)?),
                    Some(number(d).ok_or_else(not_a_date)?),
                ),
                _ => return Err(not_a_date()),
            }
        }
        [y] => (number(y).ok_or_else(not_a_date)?, None, None),
        [a, b] => {
            let m = month_from_word(a).ok_or_else(not_a_date)?;
            (number(b).ok_or_else(not_a_date)?, Some(m as i64), None)
        }
        [a, b, c] => {
            if let Some(m) = month_from_word(b) {
                (number(c).ok_or_else(not_a_date)?, Some(m as i64), Some(day_number(a).ok_or_else(not_a_date)?))
            } else if let Some(m) = month_from_word(a) {
                (number(c).ok_or_else(not_a_date)?, Some(m as i64), Some(day_number(b).ok_or_else(not_a_date)?))
            } else {
                return Err(not_a_date());
            }
        }
        _ => return Err(not_a_date()),
    };

    if year == 0 {
        return Err(ParseError::new(
            "There is no year 0: the year before 1 AD is 1 BC.",
            span,
        ));
    }
    let year = if negative { -year.abs() } else { year };
    let encoded = format!(
        "{}{}{:04}{}{}",
        if approximate { "A" } else { "" },
        if year < 0 { "-" } else { "+" },
        year.abs(),
        month.map(|m| format!("-{m:02}")).unwrap_or_default(),
        day.map(|d| format!("-{d:02}")).unwrap_or_default(),
    );
    match DateRepr::decode_verified(&encoded) {
        Ok(DateRepr::Simple(s)) => Ok(s),
        _ => Err(ParseError::new(
            format!("\"{trimmed}\" isn't a real date. Please check the day and month."),
            span,
        )),
    }
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim_end_matches('.');
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) || s.len() > 7 {
        return None;
    }
    s.parse().ok()
}

fn day_number(s: &str) -> Option<i64> {
    let s = s.trim_end_matches(['.', ',']);
    let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &s[digits.len()..];
    if !matches!(suffix, "" | "st" | "nd" | "rd" | "th") {
        return None;
    }
    number(digits)
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use stemma_date::Encodable;

    fn enc(input: &str) -> String {
        parse(input).unwrap_or_else(|e| panic!("{input}: {}", e.message)).encode().unwrap()
    }

    #[test]
    fn accepts_the_listed_forms() {
        assert_eq!(enc("21 March 1900"), "+1900-03-21");
        assert_eq!(enc("March 1900"), "+1900-03");
        assert_eq!(enc("1900"), "+1900");
        assert_eq!(enc("c. 1900"), "A+1900");
        assert_eq!(enc("about 1900"), "A+1900");
        assert_eq!(enc("before 1900"), "/+1900");
        assert_eq!(enc("after 1900"), "+1900/");
        assert_eq!(enc("since 1900"), "+1900/");
        assert_eq!(enc("1900 to 1910"), "+1900/+1910");
        assert_eq!(enc("between 1900 and 1910"), "+1900/+1910");
        assert_eq!(enc("1900 to ?"), "+1900/?");
        assert_eq!(enc("+1900-03-21"), "+1900-03-21");
        assert_eq!(enc("A+1855"), "A+1855");
    }

    #[test]
    fn accepts_common_variations() {
        assert_eq!(enc("  21 Mar 1900 "), "+1900-03-21");
        assert_eq!(enc("March 21, 1900"), "+1900-03-21");
        assert_eq!(enc("21st march 1900"), "+1900-03-21");
        assert_eq!(enc("Sept 1900"), "+1900-09");
        assert_eq!(enc("c.1900"), "A+1900");
        assert_eq!(enc("abt 1855"), "A+1855");
        assert_eq!(enc("100 BC"), "-0100");
        assert_eq!(enc("about 44 B.C."), "A-0044");
        assert_eq!(enc("AD 33"), "+0033");
        assert_eq!(enc("1900-03-21"), "+1900-03-21");
        assert_eq!(enc("from 1900 to about 1910"), "+1900/A+1910");
        assert_eq!(enc("Between March 1900 and June 1901"), "+1900-03/+1901-06");
        assert_eq!(enc("?"), "?");
        assert_eq!(enc("unknown"), "?");
    }

    #[test]
    fn explains_mistakes_plainly() {
        let e = parse("31 February 1900").unwrap_err();
        assert!(e.message.contains("isn't a real date"), "{}", e.message);
        let e = parse("Smarch 1900").unwrap_err();
        assert!(e.message.contains("doesn't look like a date"), "{}", e.message);
        let e = parse("1900 to Smarch").unwrap_err();
        assert_eq!(e.span, Some((8, 14)));
        let e = parse("0").unwrap_err();
        assert!(e.message.contains("no year 0"));
        assert!(parse("   ").is_err());
        assert!(parse("between 1900").is_err());
    }

    #[test]
    fn writes_dates_in_words() {
        let w = |s: &str| format(&DateRepr::decode_verified(s).unwrap());
        assert_eq!(w("+1900-03-21"), "21 March 1900");
        assert_eq!(w("A+1855"), "about 1855");
        assert_eq!(w("-0100"), "100 BC");
        assert_eq!(w("+1900/+1910"), "1900 to 1910");
        assert_eq!(w("+1900/?"), "1900 to ?");
        assert_eq!(w("/+1900"), "before 1900");
        assert_eq!(w("+1900/"), "since 1900");
        assert_eq!(w("+1900/P5Y"), "1900 for 5 years");
        assert_eq!(w("R3/+1900-06/P1Y"), "June 1900, every 1 year, 3 times");
        assert_eq!(w("?"), "unknown");
    }

    #[test]
    fn words_read_back_as_the_same_date() {
        for s in ["+1900-03-21", "A+1855", "-0100", "+1900/+1910", "+1900/?", "/+1900", "+1900/", "?"] {
            let d = DateRepr::decode_verified(s).unwrap();
            assert_eq!(parse(&format(&d)).unwrap(), d, "{s}");
        }
    }
}