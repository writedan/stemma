/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! GEDCOM dates into the stemma-date encoding (`host:date`).
//!
//! `ABT`, `CAL` and `EST` mark a date approximate; `BEF`, `AFT`, `BET … AND`,
//! `FROM … TO` make ranges; `INT` keeps the date and its words. A dual year
//! (`1700/01`) is read as the later year, the one a modern calendar uses.
//! Julian, Hebrew and French Republican dates are converted to the
//! Gregorian calendar; one given only to the month or year becomes the
//! range of Gregorian days it covers, except Julian, whose years and
//! months line up closely enough to keep as they are. Anything that can't
//! be read gives `None`; the importer keeps it as the date's original text.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Calendar {
    Gregorian,
    Julian,
    Hebrew,
    French,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Simple {
    year: i64,
    month: Option<u32>,
    day: Option<u32>,
    approx: bool,
}

impl Simple {
    fn encode(&self) -> String {
        let mut s = String::new();
        if self.approx {
            s.push('A');
        }
        s.push(if self.year < 0 { '-' } else { '+' });
        s.push_str(&format!("{:04}", self.year.abs()));
        if let Some(m) = self.month {
            s.push_str(&format!("-{m:02}"));
            if let Some(d) = self.day {
                s.push_str(&format!("-{d:02}"));
            }
        }
        s
    }
}

const GREGORIAN_MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
const FRENCH_MONTHS: [&str; 13] = ["VEND", "BRUM", "FRIM", "NIVO", "PLUV", "VENT", "GERM", "FLOR", "PRAI", "MESS", "THER", "FRUC", "COMP"];
const HEBREW_MONTHS: [&str; 13] = ["TSH", "CSH", "KSL", "TVT", "SHV", "ADR", "ADS", "NSN", "IYR", "SVN", "TMZ", "AAV", "ELL"];

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn gregorian_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn fixed_from_gregorian(y: i64, m: i64, d: i64) -> i64 {
    let adj = if m <= 2 { 0 } else if gregorian_leap(y) { -1 } else { -2 };
    365 * (y - 1) + floor_div(y - 1, 4) - floor_div(y - 1, 100) + floor_div(y - 1, 400) + floor_div(367 * m - 362, 12) + adj + d
}

fn gregorian_from_fixed(fixed: i64) -> (i64, u32, u32) {
    let d0 = fixed - 1;
    let n400 = floor_div(d0, 146097);
    let d1 = d0.rem_euclid(146097);
    let n100 = floor_div(d1, 36524);
    let d2 = d1.rem_euclid(36524);
    let n4 = floor_div(d2, 1461);
    let d3 = d2.rem_euclid(1461);
    let n1 = floor_div(d3, 365);
    let mut year = 400 * n400 + 100 * n100 + 4 * n4 + n1;
    if !(n100 == 4 || n1 == 4) {
        year += 1;
    }
    let prior = fixed - fixed_from_gregorian(year, 1, 1);
    let correction = if fixed < fixed_from_gregorian(year, 3, 1) { 0 } else if gregorian_leap(year) { 1 } else { 2 };
    let month = floor_div(12 * (prior + correction) + 373, 367);
    let day = fixed - fixed_from_gregorian(year, month, 1) + 1;
    (year, month as u32, day as u32)
}

fn fixed_from_julian(y: i64, m: i64, d: i64) -> i64 {
    let adj = if m <= 2 { 0 } else if y.rem_euclid(4) == 0 { -1 } else { -2 };
    -2 + 365 * (y - 1) + floor_div(y - 1, 4) + floor_div(367 * m - 362, 12) + adj + d
}

const HEBREW_EPOCH: i64 = -1373427;

fn hebrew_leap(y: i64) -> bool {
    (7 * y + 1).rem_euclid(19) < 7
}

fn hebrew_elapsed(y: i64) -> i64 {
    let months = floor_div(235 * y - 234, 19);
    let parts = 12084 + 13753 * months;
    let days = 29 * months + floor_div(parts, 25920);
    if (3 * (days + 1)).rem_euclid(7) < 3 { days + 1 } else { days }
}

fn hebrew_new_year(y: i64) -> i64 {
    let (a, b, c) = (hebrew_elapsed(y - 1), hebrew_elapsed(y), hebrew_elapsed(y + 1));
    let delay = if c - b == 356 { 2 } else if b - a == 382 { 1 } else { 0 };
    HEBREW_EPOCH + b + delay
}

/// The length of each month of Hebrew year `y`, in GEDCOM's order from
/// Tishri; Adar II is 0 days in an ordinary year.
fn hebrew_months(y: i64) -> [i64; 13] {
    let len = hebrew_new_year(y + 1) - hebrew_new_year(y);
    let heshvan = if len % 10 == 5 { 30 } else { 29 };
    let kislev = if len % 10 == 3 { 29 } else { 30 };
    let leap = hebrew_leap(y);
    [30, heshvan, kislev, 29, 30, if leap { 30 } else { 29 }, if leap { 29 } else { 0 }, 30, 29, 30, 29, 30, 29]
}

fn fixed_from_hebrew(y: i64, m: usize, d: i64) -> i64 {
    let lens = hebrew_months(y);
    let m = if m == 7 && lens[6] == 0 { 6 } else { m };
    hebrew_new_year(y) + lens[..m - 1].iter().sum::<i64>() + d - 1
}

fn french_leap(y: i64) -> bool {
    matches!(y, 3 | 7 | 11) || (y > 14 && gregorian_leap(y))
}

fn fixed_from_french(y: i64, m: i64, d: i64) -> i64 {
    let epoch = fixed_from_gregorian(1792, 9, 22);
    let before: i64 = (1..y).map(|yy| if french_leap(yy) { 366 } else { 365 }).sum();
    epoch + before + 30 * (m - 1) + d - 1
}

fn french_months(y: i64) -> [i64; 13] {
    let mut m = [30; 13];
    m[12] = if french_leap(y) { 6 } else { 5 };
    m
}

fn day_of(fixed: i64, approx: bool) -> Simple {
    let (year, month, day) = gregorian_from_fixed(fixed);
    Simple { year, month: Some(month), day: Some(day), approx }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    One(Simple),
    Span(Simple, Simple),
}

fn parse_year(s: &str) -> Option<i64> {
    let (main, dual) = match s.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    if main.is_empty() || main.len() > 4 || !main.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let y: i64 = main.parse().ok()?;
    match dual {
        Some(d) if !d.is_empty() && d.len() <= 4 && d.chars().all(|c| c.is_ascii_digit()) => Some(y + 1),
        Some(_) => None,
        None => Some(y),
    }
}

/// One date: `[@#DJULIAN@] [day] [month] year[/yy] [B.C.]`.
fn simple(words: &[&str], approx: bool) -> Option<Part> {
    let mut words: Vec<&str> = words.to_vec();
    let mut cal = Calendar::Gregorian;
    if let Some(first) = words.first() {
        let c = first.to_ascii_uppercase();
        if c.starts_with("@#D") {
            cal = match c.as_str() {
                "@#DGREGORIAN@" => Calendar::Gregorian,
                "@#DJULIAN@" => Calendar::Julian,
                "@#DHEBREW@" => Calendar::Hebrew,
                "@#DFRENCH" | "@#DFRENCH R@" => Calendar::French,
                _ => return None,
            };
            words.remove(0);
            if c == "@#DFRENCH" {
                if words.first().map(|w| w.to_ascii_uppercase()) != Some("R@".into()) {
                    return None;
                }
                words.remove(0);
            }
        }
    }
    let mut bc = false;
    if let Some(last) = words.last() {
        let l = last.to_ascii_uppercase().replace('.', "");
        if l == "BC" || l == "BCE" {
            bc = true;
            words.pop();
        }
    }
    let months: &[&str] = match cal {
        Calendar::Gregorian | Calendar::Julian => &GREGORIAN_MONTHS,
        Calendar::Hebrew => &HEBREW_MONTHS,
        Calendar::French => &FRENCH_MONTHS,
    };
    let month_of = |w: &str| months.iter().position(|m| m.eq_ignore_ascii_case(w)).map(|i| i as u32 + 1);
    let (day, month, year) = match words.as_slice() {
        [y] => (None, None, parse_year(y)?),
        [m, y] => (None, Some(month_of(m)?), parse_year(y)?),
        [d, m, y] => (Some(d.parse::<u32>().ok().filter(|d| (1..=31).contains(d))?), Some(month_of(m)?), parse_year(y)?),
        _ => return None,
    };
    if year == 0 {
        return None;
    }
    let year = if bc { -year } else { year };
    match cal {
        Calendar::Gregorian => {
            if let (Some(d), Some(m)) = (day, month) {
                if year > 0 && gregorian_from_fixed(fixed_from_gregorian(year, m as i64, d as i64)) != (year, m, d) {
                    return None;
                }
            }
            Some(Part::One(Simple { year, month, day, approx }))
        }
        Calendar::Julian => match (day, month) {
            (Some(d), Some(m)) if year > 0 => Some(Part::One(day_of(fixed_from_julian(year, m as i64, d as i64), approx))),
            _ => Some(Part::One(Simple { year, month, day, approx })),
        },
        Calendar::Hebrew | Calendar::French if year < 0 => None,
        Calendar::Hebrew => {
            let fixed = |m: usize, d: i64| fixed_from_hebrew(year, m, d);
            let lens = hebrew_months(year);
            Some(match (day, month) {
                (Some(d), Some(m)) => Part::One(day_of(fixed(m as usize, d as i64), approx)),
                (None, Some(m)) => {
                    let m = m as usize;
                    Part::Span(day_of(fixed(m, 1), approx), day_of(fixed(m, lens[m - 1].max(1)), approx))
                }
                _ => Part::Span(day_of(hebrew_new_year(year), approx), day_of(hebrew_new_year(year + 1) - 1, approx)),
            })
        }
        Calendar::French => {
            let lens = french_months(year);
            Some(match (day, month) {
                (Some(d), Some(m)) => Part::One(day_of(fixed_from_french(year, m as i64, d as i64), approx)),
                (None, Some(m)) => Part::Span(
                    day_of(fixed_from_french(year, m as i64, 1), approx),
                    day_of(fixed_from_french(year, m as i64, lens[m as usize - 1]), approx),
                ),
                _ => Part::Span(day_of(fixed_from_french(year, 1, 1), approx), day_of(fixed_from_french(year + 1, 1, 1) - 1, approx)),
            })
        }
    }
}

fn start(p: Part) -> Simple {
    match p {
        Part::One(s) | Part::Span(s, _) => s,
    }
}

fn end(p: Part) -> Simple {
    match p {
        Part::One(s) | Part::Span(_, s) => s,
    }
}

fn encode(p: Part) -> String {
    match p {
        Part::One(s) => s.encode(),
        Part::Span(a, b) => format!("{}/{}", a.encode(), b.encode()),
    }
}

fn split_at<'a>(words: &'a [&'a str], word: &str) -> Option<(&'a [&'a str], &'a [&'a str])> {
    let i = words.iter().position(|w| w.eq_ignore_ascii_case(word))?;
    Some((&words[..i], &words[i + 1..]))
}

/// A GEDCOM date as a stemma-date encoding, or `None` when it can't be
/// read.
pub fn convert(text: &str) -> Option<String> {
    strict(text).or_else(|| strict(&tidy(text)?))
}

/// Whether a date says only that it isn't known.
pub fn unknown(text: &str) -> bool {
    matches!(text.trim().trim_matches(['(', ')', '.']).to_lowercase().as_str(), "unknown" | "unk" | "?" | "not known" | "unbekannt" | "inconnu" | "desconocido" | "onbekend")
}

const MONTH_WORDS: &[(&str, &str)] = &[
    ("january", "JAN"), ("february", "FEB"), ("march", "MAR"), ("april", "APR"), ("may", "MAY"), ("june", "JUN"),
    ("july", "JUL"), ("august", "AUG"), ("september", "SEP"), ("sept", "SEP"), ("october", "OCT"), ("november", "NOV"), ("december", "DEC"),
    ("januar", "JAN"), ("jänner", "JAN"), ("februar", "FEB"), ("märz", "MAR"), ("maerz", "MAR"), ("mai", "MAY"), ("juni", "JUN"),
    ("juli", "JUL"), ("oktober", "OCT"), ("dezember", "DEC"),
    ("janvier", "JAN"), ("février", "FEB"), ("fevrier", "FEB"), ("mars", "MAR"), ("avril", "APR"), ("juin", "JUN"), ("juillet", "JUL"),
    ("août", "AUG"), ("aout", "AUG"), ("septembre", "SEP"), ("octobre", "OCT"), ("novembre", "NOV"), ("décembre", "DEC"), ("decembre", "DEC"),
    ("mär", "MAR"), ("mrz", "MAR"), ("okt", "OCT"), ("dez", "DEC"),
];

/// A date written only in numbers, when it can only mean one day:
/// `1977-04-05`, or `6/28/1969` and `28/6/1969` (no month is 28).
/// `4/5/1977` could be April or May, so it isn't read.
fn numeric(text: &str) -> Option<String> {
    let parts: Vec<&str> = text.trim().split(['/', '-', '.', ' ']).filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 || !parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let n: Vec<u32> = parts.iter().map(|p| p.parse().unwrap_or(0)).collect();
    let (day, month, year) = if parts[0].len() == 4 {
        (n[2], n[1], parts[0])
    } else if parts[2].len() == 4 {
        match (n[0], n[1]) {
            (a, b) if a > 12 && b <= 12 => (a, b, parts[2]),
            (a, b) if b > 12 && a <= 12 => (b, a, parts[2]),
            _ => return None,
        }
    } else {
        return None;
    };
    let month = GREGORIAN_MONTHS.get((month as usize).checked_sub(1)?)?;
    Some(format!("{day} {month} {year}"))
}

const WORDS: &[(&str, &str)] = &[
    ("before", "BEF"), ("bef", "BEF"), ("after", "AFT"), ("aft", "AFT"),
    ("about", "ABT"), ("abt", "ABT"), ("circa", "ABT"), ("ca", "ABT"), ("c", "ABT"), ("approx", "ABT"), ("approximately", "ABT"), ("around", "ABT"),
    ("est", "EST"), ("estimated", "EST"), ("cal", "CAL"), ("calculated", "CAL"),
    ("between", "BET"), ("bet", "BET"), ("btw", "BET"), ("and", "AND"), ("&", "AND"), ("from", "FROM"), ("to", "TO"), ("until", "TO"),
];

/// The everyday ways programs and people write dates that GEDCOM's own
/// form doesn't allow, rewritten in it: "21 February 1959", "Oct 20,
/// 1928", "23Jul1872", "Bef. Dec 1863", "1988-2009", "28 März 1886". A
/// date written only in numbers (4/5/1977) isn't guessed at: it could be
/// April or May.
fn tidy(text: &str) -> Option<String> {
    if text.contains("@#") {
        return None;
    }
    if let Some(n) = numeric(text) {
        return Some(n);
    }
    let lower = text.trim().to_lowercase().replace([',', '.'], " ");
    let mut spaced = String::new();
    let mut prev: Option<char> = None;
    for c in lower.chars() {
        if let Some(p) = prev {
            if (p.is_ascii_digit() && c.is_alphabetic()) || (p.is_alphabetic() && c.is_ascii_digit()) {
                spaced.push(' ');
            }
        }
        spaced.push(c);
        prev = Some(c);
    }
    let mut out: Vec<String> = Vec::new();
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        let is_year = |s: &str| (3..=4).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit());
        if let Some((a, b)) = t.split_once(['-', '\u{2013}']).filter(|(a, b)| is_year(a) && is_year(b)) {
            out.extend(["BET".into(), a.to_string(), "AND".into(), b.to_string()]);
        } else if ["st", "nd", "rd", "th"].contains(&t) && out.last().is_some_and(|l| l.chars().all(|c| c.is_ascii_digit())) {
        } else if t == "of" || t == "the" || t == "on" {
        } else if let Some((_, m)) = MONTH_WORDS.iter().find(|(w, _)| *w == t) {
            out.push(m.to_string());
        } else if let Some(m) = GREGORIAN_MONTHS.iter().find(|m| m.eq_ignore_ascii_case(t)) {
            out.push(m.to_string());
        } else if let Some((_, w)) = WORDS.iter().find(|(w, _)| *w == t) {
            out.push(w.to_string());
        } else if t.chars().all(|c| c.is_ascii_digit()) {
            out.push(t.to_string());
        } else {
            return None;
        }
        i += 1;
    }
    let months = |s: &String| GREGORIAN_MONTHS.contains(&s.as_str());
    let mut fixed: Vec<String> = Vec::new();
    let mut j = 0;
    while j < out.len() {
        let day = out.get(j + 1).filter(|d| d.len() <= 2 && d.chars().all(|c| c.is_ascii_digit()));
        let year = out.get(j + 2).filter(|y| y.len() >= 3 && y.chars().all(|c| c.is_ascii_digit()));
        if months(&out[j]) && day.is_some() && year.is_some() {
            fixed.push(out[j + 1].clone());
            fixed.push(out[j].clone());
            j += 2;
            continue;
        }
        fixed.push(out[j].clone());
        j += 1;
    }
    let result = fixed.join(" ");
    (result != text.trim()).then_some(result)
}

fn strict(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.find('(') {
        Some(i) => text[..i].trim(),
        None => text,
    };
    if text.is_empty() {
        return None;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let head = words[0].to_ascii_uppercase();
    let rest = &words[1..];
    match head.as_str() {
        "ABT" | "CAL" | "EST" | "ABOUT" | "CIRCA" | "C." => simple(rest, true).map(encode),
        "INT" => simple(rest, false).map(encode),
        "BEF" => simple(rest, false).map(|p| format!("/{}", end(p).encode())),
        "AFT" => simple(rest, false).map(|p| format!("{}/", start(p).encode())),
        "BET" => {
            let (a, b) = split_at(rest, "AND")?;
            Some(format!("{}/{}", start(simple(a, false)?).encode(), end(simple(b, false)?).encode()))
        }
        "FROM" => match split_at(rest, "TO") {
            Some((a, b)) => Some(format!("{}/{}", start(simple(a, false)?).encode(), end(simple(b, false)?).encode())),
            None => simple(rest, false).map(|p| format!("{}/", start(p).encode())),
        },
        "TO" => simple(rest, false).map(|p| format!("/{}", end(p).encode())),
        _ => simple(&words, false).map(encode),
    }
}

/// A stemma-date encoding as a GEDCOM date, for export.
pub fn to_gedcom(encoded: &str) -> Option<String> {
    fn one(s: &str) -> Option<String> {
        let (approx, s) = match s.strip_prefix('A') {
            Some(r) => (true, r),
            None => (false, s),
        };
        let neg = s.starts_with('-');
        let body = s.trim_start_matches(['+', '-']);
        let mut parts = body.split('-');
        let year: i64 = parts.next()?.split('T').next()?.parse().ok()?;
        let month: Option<usize> = parts.next().and_then(|m| m.parse().ok());
        let day: Option<u32> = parts.next().and_then(|d| d.split('T').next()?.parse().ok());
        let mut out = String::new();
        if approx {
            out.push_str("ABT ");
        }
        if let Some(d) = day {
            out.push_str(&format!("{d} "));
        }
        if let Some(m) = month.filter(|m| (1..=12).contains(m)) {
            out.push_str(GREGORIAN_MONTHS[m - 1]);
            out.push(' ');
        }
        out.push_str(&year.to_string());
        if neg {
            out.push_str(" B.C.");
        }
        Some(out)
    }
    let e = encoded.trim();
    if e.is_empty() || e == "?" || e.starts_with('R') {
        return None;
    }
    match e.split_once('/') {
        None => one(e),
        Some(("", b)) => Some(format!("BEF {}", one(b)?.trim_start_matches("ABT "))),
        Some((a, "")) => Some(format!("AFT {}", one(a)?.trim_start_matches("ABT "))),
        Some((a, b)) if b.starts_with('P') => one(a),
        Some((a, b)) => {
            let (a, b) = (one(a), one(b));
            match (a, b) {
                (Some(a), Some(b)) => Some(format!("BET {} AND {}", a.trim_start_matches("ABT "), b.trim_start_matches("ABT "))),
                (Some(a), None) => Some(format!("AFT {}", a.trim_start_matches("ABT "))),
                (None, Some(b)) => Some(format!("BEF {}", b.trim_start_matches("ABT "))),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> String {
        convert(s).unwrap_or_else(|| panic!("{s} wasn't read"))
    }

    #[test]
    fn every_listed_form() {
        assert_eq!(c("21 MAR 1900"), "+1900-03-21");
        assert_eq!(c("mar 1900"), "+1900-03");
        assert_eq!(c("1900"), "+1900");
        assert_eq!(c("ABT 1855"), "A+1855");
        assert_eq!(c("CAL 1855"), "A+1855");
        assert_eq!(c("EST 1 JAN 1855"), "A+1855-01-01");
        assert_eq!(c("BEF 1900"), "/+1900");
        assert_eq!(c("AFT 1900"), "+1900/");
        assert_eq!(c("BET 1900 AND 1910"), "+1900/+1910");
        assert_eq!(c("FROM 1900 TO 1910"), "+1900/+1910");
        assert_eq!(c("FROM 1900"), "+1900/");
        assert_eq!(c("TO 1910"), "/+1910");
        assert_eq!(c("INT 1 JAN 1900 (New Year's Day)"), "+1900-01-01");
        assert_eq!(c("1700/01"), "+1701");
        assert_eq!(c("12 FEB 1699/00"), "+1700-02-12");
        assert_eq!(c("44 B.C."), "-0044");
        assert_eq!(convert("(about the time of the war)"), None);
        assert_eq!(convert("31 FEB 1900"), None);
        assert_eq!(convert("sometime"), None);
    }

    #[test]
    fn everyday_forms_are_read_too() {
        assert_eq!(c("21 February 1959"), "+1959-02-21");
        assert_eq!(c("September 1848"), "+1848-09");
        assert_eq!(c("Oct 20, 1928"), "+1928-10-20");
        assert_eq!(c("23Jul1872"), "+1872-07-23");
        assert_eq!(c("Before 1951"), "/+1951");
        assert_eq!(c("Bef. Dec 1863"), "/+1863-12");
        assert_eq!(c("1988-2009"), "+1988/+2009");
        assert_eq!(c("22 Juli 1857"), "+1857-07-22");
        assert_eq!(c("28 März 1886"), "+1886-03-28");
        assert_eq!(c("the 3rd of May 1900"), "+1900-05-03");
        assert_eq!(c("about 1850"), "A+1850");
        assert_eq!(c("between 1900 and 1910"), "+1900/+1910");
        assert_eq!(convert("4/5/1977"), None, "April or May can't be told apart");
        assert_eq!(c("6/28/1969"), "+1969-06-28");
        assert_eq!(c("28.6.1969"), "+1969-06-28");
        assert_eq!(c("03 22 1928"), "+1928-03-22");
        assert_eq!(c("1977-04-05"), "+1977-04-05");
        assert_eq!(c("15 Okt 1821"), "+1821-10-15");
        assert_eq!(convert("13/13/1900"), None);
        assert_eq!(convert("18 Mar"), None);
        assert_eq!(convert("1892 1893"), None);
        assert!(unknown("Unknown") && unknown("(unknown)") && !unknown("1900"));
    }

    #[test]
    fn other_calendars_become_gregorian() {
        assert_eq!(c("@#DJULIAN@ 1 JAN 1700"), "+1700-01-11");
        assert_eq!(c("@#DJULIAN@ 4 OCT 1582"), "+1582-10-14");
        assert_eq!(c("@#DJULIAN@ 1700"), "+1700");
        assert_eq!(c("@#DHEBREW@ 1 TSH 5785"), "+2024-10-03");
        assert_eq!(c("@#DHEBREW@ 15 NSN 5784"), "+2024-04-23");
        assert_eq!(c("@#DFRENCH R@ 1 VEND 1"), "+1792-09-22");
        assert_eq!(c("@#DFRENCH R@ 18 BRUM 8"), "+1799-11-09");
        assert_eq!(c("@#DFRENCH R@ BRUM 8"), "+1799-10-23/+1799-11-21");
        assert_eq!(c("ABT @#DHEBREW@ 5785"), "A+2024-10-03/A+2025-09-22");
    }

    #[test]
    fn dates_go_back_to_gedcom() {
        assert_eq!(to_gedcom("+1900-03-21").as_deref(), Some("21 MAR 1900"));
        assert_eq!(to_gedcom("A+1855").as_deref(), Some("ABT 1855"));
        assert_eq!(to_gedcom("+1900/+1910").as_deref(), Some("BET 1900 AND 1910"));
        assert_eq!(to_gedcom("/+1900").as_deref(), Some("BEF 1900"));
        assert_eq!(to_gedcom("+1900/").as_deref(), Some("AFT 1900"));
        assert_eq!(to_gedcom("-0044").as_deref(), Some("44 B.C."));
        assert_eq!(to_gedcom("?"), None);
        for s in ["21 MAR 1900", "ABT 1855", "BET 1900 AND 1910", "BEF 1900", "AFT 1900"] {
            assert_eq!(to_gedcom(&c(s)).as_deref(), Some(s));
        }
    }
}

#[cfg(test)]
mod encoding {
    use super::convert;

    #[test]
    fn every_result_is_a_valid_date() {
        for s in ["21 MAR 1900", "ABT 1855", "BEF 1900", "AFT 1900", "BET 1900 AND 1910", "44 B.C.", "@#DFRENCH R@ BRUM 8", "ABT @#DHEBREW@ 5785", "EST 1 JAN 1855", "@#DJULIAN@ 1 JAN 1700"] {
            let e = convert(s).unwrap();
            assert!(stemma_date::DateRepr::decode_verified(&e).is_ok(), "{s} gave {e}");
        }
    }
}

/// Milliseconds since 1970 for a Gregorian day and time, for change dates.
pub fn millis(y: i64, m: u32, d: u32, hour: u32, minute: u32, second: u32) -> i64 {
    let days = fixed_from_gregorian(y, m as i64, d as i64) - fixed_from_gregorian(1970, 1, 1);
    ((days * 24 + hour as i64) * 60 + minute as i64) * 60_000 + second as i64 * 1000
}

/// The day a GEDCOM date names exactly, if it names one.
pub fn exact_day(text: &str) -> Option<(i64, u32, u32)> {
    let e = convert(text)?;
    let body = e.strip_prefix('+')?;
    let mut parts = body.split('-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((y, m, d))
}
