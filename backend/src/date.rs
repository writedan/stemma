/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use anyhow::{Context, Result, bail};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeZone {
    Local,
    Utc,
    Offset { hours: i8, minutes: i8 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimpleDate {
    pub year: i32,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
    pub timezone: Option<TimeZone>,
    pub approximate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Duration {
    pub years: Option<u32>,
    pub months: Option<u32>,
    pub days: Option<u32>,
    pub hours: Option<u32>,
    pub minutes: Option<u32>,
    pub seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateRange {
    Closed {
        start: SimpleDate,
        end: SimpleDate,
    },

    ClosedWithDuration {
        start: SimpleDate,
        duration: Duration,
    },

    OpenEndedBefore {
        end: SimpleDate,
    },

    OpenEndedAfter {
        start: SimpleDate,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateOrDateRange {
    Date(SimpleDate),
    DateRange(DateRange),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringDate {
    pub count: Option<u32>,
    pub anchor: DateOrDateRange,
    pub interval: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DateRepr {
    Simple(SimpleDate),
    Range(DateRange),
    Recurring(RecurringDate),
}

impl Serialize for DateRepr {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let encoded = self.encode().map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&encoded)
    }
}

impl<'de> Deserialize<'de> for DateRepr {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DateVisitor;

        impl<'de> Visitor<'de> for DateVisitor {
            type Value = DateRepr;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a string representing a date in a modified GEDCOM X format")
            }

            fn visit_str<E>(self, value: &str) -> Result<DateRepr, E>
            where
                E: de::Error,
            {
                decode_date(value).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_str(DateVisitor)
    }
}

trait Encodeable {
    fn encode(&self) -> Result<String>;
    fn decode(_: &str) -> Result<Self>
    where
        Self: Sized;
}

impl Encodeable for SimpleDate {
    fn decode(s: &str) -> Result<Self> {
        let mut rest = s;

        let mut approximate = false;
        if let Some(r) = rest.strip_prefix('A') {
            approximate = true;
            rest = r;
        }

        if rest.len() < 5 {
            bail!("Year requires 5 characters, found {}", rest.len());
        }

        let year: i32 = rest[..5].parse().context("Failed to parse date year")?;
        rest = &rest[5..];

        let mut month = None;
        let mut day = None;
        let mut hour = None;
        let mut minute = None;
        let mut second = None;
        let mut timezone = None;

        if let Some(r) = rest.strip_prefix('-') {
            if r.len() < 2 {
                bail!("Month requires 2 characters, got '{}'", r);
            }

            let m: u8 = r[..2].parse().context("Failed to parse date month")?;
            month = Some(m);
            rest = &r[2..];

            if let Some(r) = rest.strip_prefix('-') {
                if r.len() < 2 {
                    bail!("Day requires 2 characters, got '{}'", r);
                }

                let d: u8 = r[..2].parse().context("Failed to parse date day")?;
                day = Some(d);
                rest = &r[2..];

                if let Some(r) = rest.strip_prefix('T') {
                    if r.len() < 2 {
                        bail!("Hour requires 2 characters, got '{}'", r);
                    }

                    let h: u8 = r[..2].parse().context("Failed to parse date hour")?;
                    hour = Some(h);
                    rest = &r[2..];

                    if let Some(r) = rest.strip_prefix(':') {
                        if r.len() < 2 {
                            bail!("Minute requires 2 characters, got '{}'", r);
                        }

                        let min: u8 = r[..2].parse().context("Failed to parse date minute")?;
                        minute = Some(min);
                        rest = &r[2..];

                        if let Some(r) = rest.strip_prefix(':') {
                            if r.len() < 2 {
                                bail!("Second requires 2 characters, got '{}'", r);
                            }

                            let sec: u8 = r[..2].parse().context("Failed to parse date second")?;
                            second = Some(sec);
                            rest = &r[2..];
                        }
                    }

                    if !rest.is_empty() {
                        if rest == "Z" {
                            timezone = Some(TimeZone::Utc);
                            rest = "";
                        } else {
                            let sign = match rest.chars().next() {
                                Some('+') => 1,
                                Some('-') => -1,
                                _ => bail!("Invalid timezone: {}", rest),
                            };

                            let tz = &rest[1..];

                            if tz.len() < 2 {
                                bail!("Timezone requires 2 characters, got '{}'", tz);
                            }

                            let hh: i8 = tz[..2]
                                .parse()
                                .context("Failed to parse date timezone hour offset")?;

                            let mut mm: i8 = 0;
                            let mut consumed = 2;

                            if let Some(r) = tz.get(2..)
                                && let Some(r2) = r.strip_prefix(':')
                            {
                                if r2.len() < 2 {
                                    bail!("Timezone minutes require 2 characters, got '{}'", r2);
                                }

                                mm = r2[..2]
                                    .parse()
                                    .context("Failed to parse date timezone minute offset")?;
                                consumed += 3; // ':' + 2 digits
                            }

                            timezone = Some(TimeZone::Offset {
                                hours: sign * hh,
                                minutes: sign * mm,
                            });

                            rest = &rest[(1 + consumed)..];
                        }
                    }
                }
            }
        }

        if !rest.is_empty() {
            bail!("Unexpected trailing input: {}", rest);
        }

        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            timezone,
            approximate,
        })
    }

    fn encode(&self) -> Result<String> {
        let mut s = String::new();

        if self.approximate {
            s.push('A');
        }

        s.push_str(&format!("{:+05}", self.year));

        if let Some(month) = self.month {
            s.push_str(&format!("-{:02}", month));

            if let Some(day) = self.day {
                s.push_str(&format!("-{:02}", day));

                if let Some(hour) = self.hour {
                    s.push_str(&format!("T{:02}", hour));

                    if let Some(minute) = self.minute {
                        s.push_str(&format!(":{:02}", minute));

                        if let Some(second) = self.second {
                            s.push_str(&format!(":{:02}", second));
                        }
                    }

                    if let Some(tr) = &self.timezone {
                        match tr {
                            TimeZone::Local => {}
                            TimeZone::Utc => s.push('Z'),
                            TimeZone::Offset { hours, minutes } => {
                                let sign = if *hours >= 0 { '+' } else { '-' };
                                let hh = hours.abs();
                                let mm = minutes.abs();

                                if *minutes == 0 {
                                    s.push_str(&format!("{}{:02}", sign, hh));
                                } else {
                                    s.push_str(&format!("{}{:02}:{:02}", sign, hh, mm));
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(s)
    }
}

impl Encodeable for Duration {
    fn encode(&self) -> Result<String> {
        let mut s = String::new();
        s.push('P');

        if let Some(years) = self.years {
            s.push_str(&format!("{}Y", years));
        }

        if let Some(months) = self.months {
            s.push_str(&format!("{}M", months));
        }

        if let Some(days) = self.days {
            s.push_str(&format!("{}D", days));
        }

        if self.hours.is_some() || self.minutes.is_some() || self.seconds.is_some() {
            s.push('T');

            if let Some(hours) = self.hours {
                s.push_str(&format!("{}H", hours));
            }

            if let Some(minutes) = self.minutes {
                s.push_str(&format!("{}M", minutes));
            }

            if let Some(seconds) = self.seconds {
                s.push_str(&format!("{}S", seconds));
            }
        }

        Ok(s)
    }

    fn decode(s: &str) -> Result<Self> {
        fn parse_date_part(s: &str, duration: &mut Duration) -> Result<()> {
            let mut num_str = String::new();

            for ch in s.chars() {
                if ch.is_ascii_digit() {
                    num_str.push(ch);
                } else if !num_str.is_empty() {
                    let value = num_str.parse::<u32>()?;
                    match ch {
                        'Y' => duration.years = Some(value),
                        'M' => duration.months = Some(value),
                        'D' => duration.days = Some(value),
                        _ => bail!("Invalid date designator: {}", ch),
                    }
                    num_str.clear();
                } else {
                    bail!("Received date designator {} on empty value", ch);
                }
            }

            Ok(())
        }

        fn parse_time_part(s: &str, duration: &mut Duration) -> Result<()> {
            let mut num_str = String::new();

            for ch in s.chars() {
                if ch.is_ascii_digit() || ch == '.' {
                    num_str.push(ch);
                } else if !num_str.is_empty() {
                    let value = num_str.parse::<u32>()?;

                    match ch {
                        'H' => duration.hours = Some(value),
                        'M' => duration.minutes = Some(value),
                        'S' => duration.seconds = Some(value),
                        _ => bail!("Invalid time designator: {}", ch),
                    }
                    num_str.clear();
                } else {
                    bail!("Received time designator {} on empty value", ch);
                }
            }

            Ok(())
        }

        if !s.starts_with('P') {
            bail!("Duration must begin with P");
        }

        let mut duration = Duration {
            years: None,
            months: None,
            days: None,
            hours: None,
            minutes: None,
            seconds: None,
        };

        let s = &s[1..];

        let parts: Vec<&str> = s.split('T').collect();

        if parts.is_empty() {
            return Ok(duration);
        }

        let date_part = parts[0];
        parse_date_part(date_part, &mut duration)?;

        if parts.len() > 1 {
            let time_part = parts[1];
            parse_time_part(time_part, &mut duration)?;
        }

        Ok(duration)
    }
}

impl Encodeable for DateRange {
    fn decode(s: &str) -> Result<Self> {
        let parts: Vec<&str> = s.split('/').collect();

        if parts.len() != 2 {
            bail!("Expected 2 parts separated by '/', found {}", parts.len());
        }

        let left = parts[0];
        let right = parts[1];

        match (left.is_empty(), right.is_empty()) {
            (true, false) => {
                let end = SimpleDate::decode(right).context(
                    "Failed to decode component date while decoding open ended before date range",
                )?;
                Ok(DateRange::OpenEndedBefore { end })
            }

            (false, true) => {
                let start = SimpleDate::decode(left).context(
                    "Failed to decode component date while decoding open ended after date range",
                )?;
                Ok(DateRange::OpenEndedAfter { start })
            }

            (false, false) => {
                let start = SimpleDate::decode(left).context(
                    "Failed to decode left component date while decoding closed date range",
                )?;

                if right.starts_with('P') {
                    let duration = Duration::decode(right).context(
                        "Failed to decode component duration while decoding closed date range",
                    )?;
                    Ok(DateRange::ClosedWithDuration { start, duration })
                } else {
                    let end = SimpleDate::decode(right).context(
                        "Failed to decond right component date while decoding closed date range",
                    )?;
                    Ok(DateRange::Closed { start, end })
                }
            }

            (true, true) => bail!("Both sides of date range are empty"),
        }
    }

    fn encode(&self) -> Result<String> {
        match self {
            DateRange::Closed { start, end } => {
                Ok(format!("{}/{}", start.encode()?, end.encode()?))
            }
            DateRange::ClosedWithDuration { start, duration } => {
                Ok(format!("{}/{}", start.encode()?, duration.encode()?))
            }
            DateRange::OpenEndedBefore { end } => Ok(format!("/{}", end.encode()?)),
            DateRange::OpenEndedAfter { start } => Ok(format!("{}/", start.encode()?)),
        }
    }
}

impl Encodeable for DateOrDateRange {
    fn decode(s: &str) -> Result<Self> {
        if s.contains("/") {
            Ok(DateOrDateRange::DateRange(DateRange::decode(s).context(
                "Failed to decode date range while decoding <Date|DateRange>",
            )?))
        } else {
            Ok(DateOrDateRange::Date(SimpleDate::decode(s).context(
                "Failed to decode simple date while decoding <Date|DateRange>",
            )?))
        }
    }

    fn encode(&self) -> Result<String> {
        match self {
            DateOrDateRange::Date(date) => date.encode(),
            DateOrDateRange::DateRange(range) => range.encode(),
        }
    }
}

impl Encodeable for DateRepr {
    fn decode(s: &str) -> Result<Self> {
        // ---- Recurring ----
        if let Some(rest) = s.strip_prefix('R') {
            let parts = rest.split('/').collect::<Vec<_>>();

            if parts.len() < 3 {
                bail!("Expected at least 3 parts, found {}", parts.len());
            }

            let count = if parts[0].is_empty() {
                None
            } else {
                Some(
                    parts[0]
                        .parse::<u32>()
                        .context("Failed to parse recurrence count")?,
                )
            };

            let duration_str = parts[parts.len() - 1];
            let anchor_str = parts[1..parts.len() - 1].join("/");

            let anchor = DateOrDateRange::decode(&anchor_str)
                .context("Failed to decode recurrence anchor")?;
            let interval =
                Duration::decode(duration_str).context("Failed to decode recurrence interval")?;

            return Ok(DateRepr::Recurring(RecurringDate {
                count,
                anchor,
                interval,
            }));
        }

        // ---- Range ----
        if s.contains('/') {
            return Ok(DateRepr::Range(DateRange::decode(s)?));
        }

        // ---- Simple ----
        let date = SimpleDate::decode(s)?;
        Ok(DateRepr::Simple(date))
    }

    fn encode(&self) -> Result<String> {
        match self {
            DateRepr::Simple(instant) => instant.encode(),
            DateRepr::Range(range) => range.encode(),
            DateRepr::Recurring(date) => {
                let mut s = String::new();
                if date.count.is_some() {
                    s.push_str(&format!("R{}/", date.count.unwrap()));
                } else {
                    s.push_str("R/");
                }

                s.push_str(&format!("{}/", date.anchor.encode()?));
                s.push_str(&date.interval.encode()?);
                Ok(s)
            }
        }
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u8) -> Result<u8> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Ok(31),
        4 | 6 | 9 | 11 => Ok(30),
        2 => {
            if is_leap_year(year) {
                Ok(29)
            } else {
                Ok(28)
            }
        }
        _ => bail!("Requested days in month {} for year {}", month, year),
    }
}

fn verify_duration(d: &Duration) -> Result<()> {
    if d.years.is_none()
        && d.months.is_none()
        && d.days.is_none()
        && d.hours.is_none()
        && d.minutes.is_none()
        && d.seconds.is_none()
    {
        bail!("Duration must specify at least one component");
    }

    Ok(())
}

fn verify_simple(instant: &SimpleDate) -> Result<()> {
    if instant.year == 0 {
        bail!("Year 0 does not exist");
    }

    if let Some(month) = instant.month
        && !(1..=12).contains(&month)
    {
        bail!("Month must be in [1, 12], got {}", month);
    }

    if let Some(day) = instant.day {
        if !(1..=31).contains(&day) {
            bail!("Day must be in [1, 31], got {}", day);
        }

        if let Some(month) = instant.month {
            let max = days_in_month(instant.year, month)?;
            if day > max {
                bail!(
                    "Invalid calendar date: {:04}-{:02}-{:02}",
                    instant.year,
                    month,
                    day
                );
            }
        }
    }

    if let Some(hour) = instant.hour
        && !(0..=23).contains(&hour)
    {
        bail!("Hour must be in [0, 23], got {}", hour);
    }

    if let Some(minute) = instant.minute
        && !(0..=59).contains(&minute)
    {
        bail!("Minute must be in [0, 59], got {}", minute);
    }

    if let Some(second) = instant.second
        && !(0..=59).contains(&second)
    {
        bail!("Second must be in [0, 59], got {}", second);
    }

    if let Some(TimeZone::Offset { hours, minutes }) = &instant.timezone {
        if !(-23..=23).contains(hours) {
            bail!("Timezone hour offset must be in [-23, 23], got {}", hours);
        }

        if !(-59..=59).contains(minutes) {
            bail!(
                "Timezone minute offset must be in [-59, 59], got {}",
                minutes
            );
        }
    }

    Ok(())
}

fn verify_date(d: &DateRepr) -> Result<()> {
    match d {
        DateRepr::Simple(instant) => {
            verify_simple(instant)?;
        }

        DateRepr::Range(DateRange::OpenEndedAfter { start }) => {
            verify_simple(start)?;
        }

        DateRepr::Range(DateRange::OpenEndedBefore { end }) => {
            verify_simple(end)?;
        }

        DateRepr::Range(DateRange::Closed { start, end }) => {
            verify_simple(start)?;
            verify_simple(end)?;
        }

        DateRepr::Range(DateRange::ClosedWithDuration { start, duration }) => {
            verify_simple(start)?;
            verify_duration(duration)?;
        }

        DateRepr::Recurring(RecurringDate {
            anchor,
            interval,
            count,
        }) => {
            match anchor {
                DateOrDateRange::Date(date) => {
                    verify_simple(date)?;
                }
                DateOrDateRange::DateRange(range) => {
                    verify_date(&DateRepr::Range(range.clone()))?;
                }
            }

            verify_duration(interval)?;

            if let Some(c) = count
                && *c == 0
            {
                bail!("Recurring count must be > 0 if specified");
            }
        }
    }

    Ok(())
}

pub fn decode_date(s: &str) -> Result<DateRepr> {
    let date = DateRepr::decode(s).context(format!("Failed to parse date: {}", s))?;
    verify_date(&date).context(format!("Failed to parse date: {}", s))?;
    Ok(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ============================================================================
    // SimpleDate Tests
    // ============================================================================

    #[test]
    fn test_simple_date_year_only() {
        let date = SimpleDate::decode("+2024").unwrap();
        assert_eq!(date.year, 2024);
        assert_eq!(date.month, None);
        assert!(!date.approximate);
        assert_eq!(date.encode().unwrap(), "+2024");
    }

    #[test]
    fn test_simple_date_negative_year() {
        let date = SimpleDate::decode("-0500").unwrap();
        assert_eq!(date.year, -500);
        assert_eq!(date.encode().unwrap(), "-0500");
    }

    #[test]
    fn test_simple_date_year_month() {
        let date = SimpleDate::decode("+2024-03").unwrap();
        assert_eq!(date.year, 2024);
        assert_eq!(date.month, Some(3));
        assert_eq!(date.day, None);
        assert_eq!(date.encode().unwrap(), "+2024-03");
    }

    #[test]
    fn test_simple_date_full_date() {
        let date = SimpleDate::decode("+2024-03-15").unwrap();
        assert_eq!(date.year, 2024);
        assert_eq!(date.month, Some(3));
        assert_eq!(date.day, Some(15));
        assert_eq!(date.encode().unwrap(), "+2024-03-15");
    }

    #[test]
    fn test_simple_date_with_time() {
        let date = SimpleDate::decode("+2024-03-15T14").unwrap();
        assert_eq!(date.hour, Some(14));
        assert_eq!(date.minute, None);
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14");
    }

    #[test]
    fn test_simple_date_with_hour_minute() {
        let date = SimpleDate::decode("+2024-03-15T14:30").unwrap();
        assert_eq!(date.hour, Some(14));
        assert_eq!(date.minute, Some(30));
        assert_eq!(date.second, None);
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30");
    }

    #[test]
    fn test_simple_date_with_full_time() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45").unwrap();
        assert_eq!(date.hour, Some(14));
        assert_eq!(date.minute, Some(30));
        assert_eq!(date.second, Some(45));
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45");
    }

    #[test]
    fn test_simple_date_with_utc_timezone() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45Z").unwrap();
        assert_eq!(date.timezone, Some(TimeZone::Utc));
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45Z");
    }

    #[test]
    fn test_simple_date_with_positive_offset() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45+05").unwrap();
        assert_eq!(
            date.timezone,
            Some(TimeZone::Offset {
                hours: 5,
                minutes: 0
            })
        );
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45+05");
    }

    #[test]
    fn test_simple_date_with_negative_offset() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45-08").unwrap();
        assert_eq!(
            date.timezone,
            Some(TimeZone::Offset {
                hours: -8,
                minutes: 0
            })
        );
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45-08");
    }

    #[test]
    fn test_simple_date_with_offset_minutes() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45+05:30").unwrap();
        assert_eq!(
            date.timezone,
            Some(TimeZone::Offset {
                hours: 5,
                minutes: 30
            })
        );
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45+05:30");
    }

    #[test]
    fn test_simple_date_with_negative_offset_minutes() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45-03:30").unwrap();
        assert_eq!(
            date.timezone,
            Some(TimeZone::Offset {
                hours: -3,
                minutes: -30
            })
        );
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45-03:30");
    }

    #[test]
    fn test_simple_date_approximate() {
        let date = SimpleDate::decode("A+2024-03-15").unwrap();
        assert!(date.approximate);
        assert_eq!(date.year, 2024);
        assert_eq!(date.encode().unwrap(), "A+2024-03-15");
    }

    #[test]
    fn test_simple_date_approximate_year_only() {
        let date = SimpleDate::decode("A+1800").unwrap();
        assert!(date.approximate);
        assert_eq!(date.year, 1800);
        assert_eq!(date.encode().unwrap(), "A+1800");
    }

    #[test]
    fn test_simple_date_invalid_year_too_short() {
        assert!(SimpleDate::decode("+202").is_err());
    }

    #[test]
    fn test_simple_date_invalid_month() {
        assert!(decode_date("+2024-13").is_err());
    }

    #[test]
    fn test_simple_date_trailing_input() {
        assert!(SimpleDate::decode("+2024-03-15EXTRA").is_err());
    }

    #[test]
    fn test_simple_date_invalid_timezone() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:45X").is_err());
    }

    // ============================================================================
    // Duration Tests
    // ============================================================================

    #[test]
    fn test_duration_years_only() {
        let duration = Duration::decode("P5Y").unwrap();
        assert_eq!(duration.years, Some(5));
        assert_eq!(duration.months, None);
        assert_eq!(duration.encode().unwrap(), "P5Y");
    }

    #[test]
    fn test_duration_months_only() {
        let duration = Duration::decode("P3M").unwrap();
        assert_eq!(duration.months, Some(3));
        assert_eq!(duration.encode().unwrap(), "P3M");
    }

    #[test]
    fn test_duration_days_only() {
        let duration = Duration::decode("P10D").unwrap();
        assert_eq!(duration.days, Some(10));
        assert_eq!(duration.encode().unwrap(), "P10D");
    }

    #[test]
    fn test_duration_years_months_days() {
        let duration = Duration::decode("P1Y2M15D").unwrap();
        assert_eq!(duration.years, Some(1));
        assert_eq!(duration.months, Some(2));
        assert_eq!(duration.days, Some(15));
        assert_eq!(duration.encode().unwrap(), "P1Y2M15D");
    }

    #[test]
    fn test_duration_hours_only() {
        let duration = Duration::decode("PT5H").unwrap();
        assert_eq!(duration.hours, Some(5));
        assert_eq!(duration.encode().unwrap(), "PT5H");
    }

    #[test]
    fn test_duration_minutes_only() {
        let duration = Duration::decode("PT30M").unwrap();
        assert_eq!(duration.minutes, Some(30));
        assert_eq!(duration.encode().unwrap(), "PT30M");
    }

    #[test]
    fn test_duration_seconds_only() {
        let duration = Duration::decode("PT45S").unwrap();
        assert_eq!(duration.seconds, Some(45));
        assert_eq!(duration.encode().unwrap(), "PT45S");
    }

    #[test]
    fn test_duration_full_time() {
        let duration = Duration::decode("PT2H30M15S").unwrap();
        assert_eq!(duration.hours, Some(2));
        assert_eq!(duration.minutes, Some(30));
        assert_eq!(duration.seconds, Some(15));
        assert_eq!(duration.encode().unwrap(), "PT2H30M15S");
    }

    #[test]
    fn test_duration_complete() {
        let duration = Duration::decode("P1Y2M3DT4H5M6S").unwrap();
        assert_eq!(duration.years, Some(1));
        assert_eq!(duration.months, Some(2));
        assert_eq!(duration.days, Some(3));
        assert_eq!(duration.hours, Some(4));
        assert_eq!(duration.minutes, Some(5));
        assert_eq!(duration.seconds, Some(6));
        assert_eq!(duration.encode().unwrap(), "P1Y2M3DT4H5M6S");
    }

    #[test]
    fn test_duration_empty() {
        let duration = Duration::decode("P").unwrap();
        assert_eq!(duration.years, None);
        assert_eq!(duration.encode().unwrap(), "P");
    }

    #[test]
    fn test_duration_missing_p() {
        assert!(Duration::decode("5Y").is_err());
    }

    #[test]
    fn test_duration_large_numbers() {
        let duration = Duration::decode("P365D").unwrap();
        assert_eq!(duration.days, Some(365));
        assert_eq!(duration.encode().unwrap(), "P365D");
    }

    // ============================================================================
    // DateRange Tests
    // ============================================================================

    #[test]
    fn test_date_range_closed() {
        let range = DateRange::decode("+2024-01-01/+2024-12-31").unwrap();
        match range {
            DateRange::Closed { ref start, ref end } => {
                assert_eq!(start.year, 2024);
                assert_eq!(start.month, Some(1));
                assert_eq!(end.month, Some(12));
            }
            _ => panic!("Expected Closed variant"),
        }
        assert_eq!(range.encode().unwrap(), "+2024-01-01/+2024-12-31");
    }

    #[test]
    fn test_date_range_with_duration() {
        let range = DateRange::decode("+2024-01-01/P1Y").unwrap();
        match range {
            DateRange::ClosedWithDuration {
                ref start,
                ref duration,
            } => {
                assert_eq!(start.year, 2024);
                assert_eq!(duration.years, Some(1));
            }
            _ => panic!("Expected ClosedWithDuration variant"),
        }
        assert_eq!(range.encode().unwrap(), "+2024-01-01/P1Y");
    }

    #[test]
    fn test_date_range_open_ended_before() {
        let range = DateRange::decode("/+2024-12-31").unwrap();
        match range {
            DateRange::OpenEndedBefore { ref end } => {
                assert_eq!(end.year, 2024);
                assert_eq!(end.month, Some(12));
            }
            _ => panic!("Expected OpenEndedBefore variant"),
        }
        assert_eq!(range.encode().unwrap(), "/+2024-12-31");
    }

    #[test]
    fn test_date_range_open_ended_after() {
        let range = DateRange::decode("+2024-01-01/").unwrap();
        match range {
            DateRange::OpenEndedAfter { ref start } => {
                assert_eq!(start.year, 2024);
                assert_eq!(start.month, Some(1));
            }
            _ => panic!("Expected OpenEndedAfter variant"),
        }
        assert_eq!(range.encode().unwrap(), "+2024-01-01/");
    }

    #[test]
    fn test_date_range_both_empty() {
        assert!(DateRange::decode("/").is_err());
    }

    #[test]
    fn test_date_range_invalid_format() {
        assert!(DateRange::decode("+2024-01-01").is_err());
    }

    #[test]
    fn test_date_range_with_time() {
        let range = DateRange::decode("+2024-01-01T00:00:00/+2024-12-31T23:59:59").unwrap();
        match range {
            DateRange::Closed { start, end } => {
                assert_eq!(start.hour, Some(0));
                assert_eq!(end.hour, Some(23));
            }
            _ => panic!("Expected Closed variant"),
        }
    }

    // ============================================================================
    // DateOrDateRange Tests
    // ============================================================================

    #[test]
    fn test_date_or_range_simple_date() {
        let dor = DateOrDateRange::decode("+2024-03-15").unwrap();
        match dor {
            DateOrDateRange::Date(ref date) => {
                assert_eq!(date.year, 2024);
                assert_eq!(date.month, Some(3));
            }
            _ => panic!("Expected Date variant"),
        }
        assert_eq!(dor.encode().unwrap(), "+2024-03-15");
    }

    #[test]
    fn test_date_or_range_date_range() {
        let dor = DateOrDateRange::decode("+2024-01-01/+2024-12-31").unwrap();
        match dor {
            DateOrDateRange::DateRange(range) => match range {
                DateRange::Closed { .. } => {}
                _ => panic!("Expected Closed range"),
            },
            _ => panic!("Expected DateRange variant"),
        }
    }

    // ============================================================================
    // Date (Recurring) Tests
    // ============================================================================

    #[test]
    fn test_recurring_date_with_count() {
        let date = DateRepr::decode("R5/+2024-01-01/P1M").unwrap();
        match date {
            DateRepr::Recurring(ref rec) => {
                assert_eq!(rec.count, Some(5));
                assert_eq!(rec.interval.months, Some(1));
            }
            _ => panic!("Expected Recurring variant"),
        }
        assert_eq!(date.encode().unwrap(), "R5/+2024-01-01/P1M");
    }

    #[test]
    fn test_recurring_date_without_count() {
        let date = DateRepr::decode("R/+2024-01-01/P7D").unwrap();
        match date {
            DateRepr::Recurring(rec) => {
                assert_eq!(rec.count, None);
            }
            _ => panic!("Expected Recurring variant"),
        }
    }

    #[test]
    fn test_recurring_date_with_range_anchor() {
        let date = DateRepr::decode("R3/+2024-01-01/+2024-01-07/P1M").unwrap();
        match date {
            DateRepr::Recurring(rec) => {
                assert_eq!(rec.count, Some(3));
                match rec.anchor {
                    DateOrDateRange::DateRange(_) => {}
                    _ => panic!("Expected DateRange anchor"),
                }
            }
            _ => panic!("Expected Recurring variant"),
        }
    }

    #[test]
    fn test_recurring_date_invalid_format() {
        assert!(DateRepr::decode("R5/+2024-01-01").is_err());
    }

    #[test]
    fn test_date_simple() {
        let date = DateRepr::decode("+2024-03-15").unwrap();
        match date {
            DateRepr::Simple(ref simple) => {
                assert_eq!(simple.year, 2024);
            }
            _ => panic!("Expected Simple variant"),
        }
        assert_eq!(date.encode().unwrap(), "+2024-03-15");
    }

    #[test]
    fn test_date_range() {
        let date = DateRepr::decode("+2024-01-01/+2024-12-31").unwrap();
        match date {
            DateRepr::Range(_) => {}
            _ => panic!("Expected Range variant"),
        }
    }

    // ============================================================================
    // Round-trip Tests
    // ============================================================================

    #[test]
    fn test_roundtrip_simple_date_complete() {
        let original = "+2024-03-15T14:30:45+05:30";
        let decoded = SimpleDate::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!(original, encoded);
    }

    #[test]
    fn test_roundtrip_duration() {
        let original = "P1Y2M3DT4H5M6S";
        let decoded = Duration::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!(original, encoded);
    }

    #[test]
    fn test_roundtrip_date_range() {
        let original = "+2024-01-01/+2024-12-31";
        let decoded = DateRange::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!(original, encoded);
    }

    #[test]
    fn test_roundtrip_recurring() {
        let original = "R5/+2024-01-01/P1M";
        let decoded = DateRepr::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!(original, encoded);
    }

    // ============================================================================
    // Edge Cases
    // ============================================================================

    #[test]
    fn test_year_zero() {
        let date = SimpleDate::decode("+0000").unwrap();
        assert_eq!(date.year, 0);
        assert_eq!(date.encode().unwrap(), "+0000");
    }

    #[test]
    fn test_large_year() {
        let date = SimpleDate::decode("+9999").unwrap();
        assert_eq!(date.year, 9999);
        assert_eq!(date.encode().unwrap(), "+9999");
    }

    #[test]
    fn test_timezone_offset_zero() {
        let date = SimpleDate::decode("+2024-01-01T12:00:00+00").unwrap();
        assert_eq!(
            date.timezone,
            Some(TimeZone::Offset {
                hours: 0,
                minutes: 0
            })
        );
    }

    #[test]
    fn test_duration_mixed_date_time() {
        let duration = Duration::decode("P15DT12H").unwrap();
        assert_eq!(duration.days, Some(15));
        assert_eq!(duration.hours, Some(12));
        assert_eq!(duration.minutes, None);
    }

    #[test]
    fn test_approximate_with_full_datetime() {
        let date = SimpleDate::decode("A+2024-03-15T14:30:45Z").unwrap();
        assert!(date.approximate);
        assert_eq!(date.timezone, Some(TimeZone::Utc));
    }

    // ============================================================================
    // Additional SimpleDate Edge Cases
    // ============================================================================

    #[test]
    fn test_simple_date_month_without_day_no_time() {
        let date = SimpleDate::decode("+2024-06").unwrap();
        assert_eq!(date.year, 2024);
        assert_eq!(date.month, Some(6));
        assert_eq!(date.day, None);
        assert_eq!(date.hour, None);
    }

    #[test]
    fn test_simple_date_hour_without_minutes() {
        let date = SimpleDate::decode("+2024-03-15T09").unwrap();
        assert_eq!(date.hour, Some(9));
        assert_eq!(date.minute, None);
        assert_eq!(date.timezone, None);
    }

    #[test]
    fn test_simple_date_local_timezone_implicit() {
        let date = SimpleDate::decode("+2024-03-15T14:30").unwrap();
        assert_eq!(date.timezone, None);
    }

    #[test]
    fn test_simple_date_encode_local_timezone() {
        let date = SimpleDate {
            year: 2024,
            month: Some(3),
            day: Some(15),
            hour: Some(14),
            minute: Some(30),
            second: None,
            timezone: Some(TimeZone::Local),
            approximate: false,
        };
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30");
    }

    #[test]
    fn test_simple_date_month_too_short() {
        assert!(SimpleDate::decode("+2024-").is_err());
    }

    #[test]
    fn test_simple_date_day_too_short() {
        assert!(SimpleDate::decode("+2024-03-").is_err());
    }

    #[test]
    fn test_simple_date_hour_too_short() {
        assert!(SimpleDate::decode("+2024-03-15T").is_err());
    }

    #[test]
    fn test_simple_date_minute_too_short() {
        assert!(SimpleDate::decode("+2024-03-15T14:").is_err());
    }

    #[test]
    fn test_simple_date_second_too_short() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:").is_err());
    }

    #[test]
    fn test_simple_date_timezone_too_short() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:45+").is_err());
    }

    #[test]
    fn test_simple_date_timezone_minutes_too_short() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:45+05:").is_err());
    }

    #[test]
    fn test_simple_date_invalid_month_parse() {
        assert!(SimpleDate::decode("+2024-XX").is_err());
    }

    #[test]
    fn test_simple_date_invalid_day_parse() {
        assert!(SimpleDate::decode("+2024-03-XX").is_err());
    }

    #[test]
    fn test_simple_date_invalid_hour_parse() {
        assert!(SimpleDate::decode("+2024-03-15TXX").is_err());
    }

    #[test]
    fn test_simple_date_invalid_minute_parse() {
        assert!(SimpleDate::decode("+2024-03-15T14:XX").is_err());
    }

    #[test]
    fn test_simple_date_invalid_second_parse() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:XX").is_err());
    }

    #[test]
    fn test_simple_date_invalid_timezone_hour_parse() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:45+XX").is_err());
    }

    #[test]
    fn test_simple_date_invalid_timezone_minute_parse() {
        assert!(SimpleDate::decode("+2024-03-15T14:30:45+05:XX").is_err());
    }

    #[test]
    fn test_simple_date_year_parse_error() {
        assert!(SimpleDate::decode("ABCDE").is_err());
    }

    #[test]
    fn test_simple_date_encode_with_seconds_no_minutes() {
        // This tests the encoding path where we have seconds
        let date = SimpleDate {
            year: 2024,
            month: Some(3),
            day: Some(15),
            hour: Some(14),
            minute: Some(30),
            second: Some(45),
            timezone: None,
            approximate: false,
        };
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45");
    }

    #[test]
    fn test_simple_date_encode_negative_offset_with_minutes() {
        let date = SimpleDate {
            year: 2024,
            month: Some(3),
            day: Some(15),
            hour: Some(14),
            minute: Some(30),
            second: Some(45),
            timezone: Some(TimeZone::Offset {
                hours: -5,
                minutes: -30,
            }),
            approximate: false,
        };
        assert_eq!(date.encode().unwrap(), "+2024-03-15T14:30:45-05:30");
    }

    // ============================================================================
    // Additional Duration Edge Cases
    // ============================================================================

    #[test]
    fn test_duration_invalid_designator() {
        assert!(Duration::decode("P5X").is_err());
    }

    #[test]
    fn test_duration_invalid_time_designator() {
        assert!(Duration::decode("PT5X").is_err());
    }

    #[test]
    fn test_duration_only_t_separator() {
        let duration = Duration::decode("PT").unwrap();
        assert_eq!(duration.hours, None);
        assert_eq!(duration.minutes, None);
        assert_eq!(duration.seconds, None);
    }

    #[test]
    fn test_duration_encode_date_and_time() {
        let duration = Duration {
            years: Some(1),
            months: None,
            days: Some(5),
            hours: Some(3),
            minutes: None,
            seconds: Some(30),
        };
        assert_eq!(duration.encode().unwrap(), "P1Y5DT3H30S");
    }

    #[test]
    fn test_duration_encode_only_time() {
        let duration = Duration {
            years: None,
            months: None,
            days: None,
            hours: Some(2),
            minutes: Some(15),
            seconds: None,
        };
        assert_eq!(duration.encode().unwrap(), "PT2H15M");
    }

    #[test]
    fn test_duration_invalid_number() {
        assert!(Duration::decode("PXXY").is_err());
    }

    // ============================================================================
    // Additional DateRange Edge Cases
    // ============================================================================

    #[test]
    fn test_date_range_too_many_parts() {
        assert!(DateRange::decode("+2024-01-01/+2024-06-01/+2024-12-31").is_err());
    }

    #[test]
    fn test_date_range_one_part() {
        assert!(DateRange::decode("+2024-01-01").is_err());
    }

    #[test]
    fn test_date_range_invalid_left_date() {
        assert!(DateRange::decode("INVALID/+2024-12-31").is_err());
    }

    #[test]
    fn test_date_range_invalid_right_date() {
        assert!(DateRange::decode("+2024-01-01/INVALID").is_err());
    }

    #[test]
    fn test_date_range_invalid_duration() {
        assert!(DateRange::decode("+2024-01-01/PINVALID").is_err());
    }

    #[test]
    fn test_date_range_open_ended_before_invalid() {
        assert!(DateRange::decode("/INVALID").is_err());
    }

    #[test]
    fn test_date_range_open_ended_after_invalid() {
        assert!(DateRange::decode("INVALID/").is_err());
    }

    // ============================================================================
    // Additional DateOrDateRange Tests
    // ============================================================================

    #[test]
    fn test_date_or_range_encode_date() {
        let dor = DateOrDateRange::Date(SimpleDate {
            year: 2024,
            month: Some(6),
            day: Some(15),
            hour: None,
            minute: None,
            second: None,
            timezone: None,
            approximate: false,
        });
        assert_eq!(dor.encode().unwrap(), "+2024-06-15");
    }

    #[test]
    fn test_date_or_range_encode_range() {
        let dor = DateOrDateRange::DateRange(DateRange::OpenEndedBefore {
            end: SimpleDate {
                year: 2024,
                month: Some(12),
                day: Some(31),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
        });
        assert_eq!(dor.encode().unwrap(), "/+2024-12-31");
    }

    // ============================================================================
    // Additional DateRepr (Recurring) Tests
    // ============================================================================

    #[test]
    fn test_recurring_date_too_few_parts() {
        assert!(DateRepr::decode("R5/+2024-01-01").is_err());
    }

    #[test]
    fn test_recurring_date_invalid_count() {
        assert!(DateRepr::decode("RINVALID/+2024-01-01/P1M").is_err());
    }

    #[test]
    fn test_recurring_date_invalid_anchor() {
        assert!(DateRepr::decode("R5/INVALID/P1M").is_err());
    }

    #[test]
    fn test_recurring_date_invalid_interval() {
        assert!(DateRepr::decode("R5/+2024-01-01/INVALID").is_err());
    }

    #[test]
    fn test_recurring_date_encode_with_count() {
        let rec = DateRepr::Recurring(RecurringDate {
            count: Some(10),
            anchor: DateOrDateRange::Date(SimpleDate {
                year: 2024,
                month: Some(1),
                day: Some(1),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            }),
            interval: Duration {
                years: None,
                months: Some(1),
                days: None,
                hours: None,
                minutes: None,
                seconds: None,
            },
        });
        assert_eq!(rec.encode().unwrap(), "R10/+2024-01-01/P1M");
    }

    #[test]
    fn test_recurring_date_encode_without_count() {
        let rec = DateRepr::Recurring(RecurringDate {
            count: None,
            anchor: DateOrDateRange::Date(SimpleDate {
                year: 2024,
                month: Some(1),
                day: Some(1),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            }),
            interval: Duration {
                years: None,
                months: None,
                days: Some(7),
                hours: None,
                minutes: None,
                seconds: None,
            },
        });
        assert_eq!(rec.encode().unwrap(), "R/+2024-01-01/P7D");
    }

    #[test]
    fn test_date_repr_encode_simple() {
        let date = DateRepr::Simple(SimpleDate {
            year: 2024,
            month: Some(3),
            day: Some(15),
            hour: None,
            minute: None,
            second: None,
            timezone: None,
            approximate: false,
        });
        assert_eq!(date.encode().unwrap(), "+2024-03-15");
    }

    #[test]
    fn test_date_repr_encode_range() {
        let date = DateRepr::Range(DateRange::OpenEndedAfter {
            start: SimpleDate {
                year: 2024,
                month: Some(1),
                day: Some(1),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
        });
        assert_eq!(date.encode().unwrap(), "+2024-01-01/");
    }

    // ============================================================================
    // Serialization/Deserialization Tests
    // ============================================================================

    #[test]
    fn test_date_repr_serialize() {
        let date = DateRepr::Simple(SimpleDate {
            year: 2024,
            month: Some(3),
            day: Some(15),
            hour: None,
            minute: None,
            second: None,
            timezone: None,
            approximate: false,
        });

        let json = serde_json::to_string(&date).unwrap();
        assert_eq!(json, "\"+2024-03-15\"");
    }

    #[test]
    fn test_date_repr_deserialize() {
        let json = "\"+2024-03-15\"";
        let date: DateRepr = serde_json::from_str(json).unwrap();

        match date {
            DateRepr::Simple(ref simple) => {
                assert_eq!(simple.year, 2024);
                assert_eq!(simple.month, Some(3));
                assert_eq!(simple.day, Some(15));
            }
            _ => panic!("Expected Simple variant"),
        }
    }

    #[test]
    fn test_date_repr_deserialize_error() {
        let json = "\"INVALID\"";
        let result: Result<DateRepr, _> = serde_json::from_str(json);
        assert!(result.is_err());
    }

    #[test]
    fn test_decode_date_helper() {
        let result = decode_date("+2024-03-15").unwrap();
        match result {
            DateRepr::Simple(date) => {
                assert_eq!(date.year, 2024);
            }
            _ => panic!("Expected Simple variant"),
        }
    }

    #[test]
    fn test_decode_date_helper_error() {
        let result = decode_date("INVALID");
        assert!(result.is_err());
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(err_msg.contains("Failed to parse date"));
    }

    // ============================================================================
    // Complex Roundtrip Tests
    // ============================================================================

    #[test]
    fn test_roundtrip_approximate_with_timezone() {
        let original = "A+2024-03-15T14:30:45-08:00";
        let decoded = SimpleDate::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!("A+2024-03-15T14:30:45-08", encoded); // timezone minute offset is filtered out
    }

    #[test]
    fn test_roundtrip_recurring_with_range_anchor() {
        let original = "R3/+2024-01-01/+2024-01-07/P1M";
        let decoded = DateRepr::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!(original, encoded);
    }

    #[test]
    fn test_roundtrip_open_ended_with_duration() {
        let original = "+2024-01-01/P6M";
        let decoded = DateRange::decode(original).unwrap();
        let encoded = decoded.encode().unwrap();
        assert_eq!(original, encoded);
    }

    // ============================================================================
    // Additional Edge Cases for Branches
    // ============================================================================

    #[test]
    fn test_timezone_positive_with_minutes() {
        let date = SimpleDate::decode("+2024-03-15T14:30:45+05:45").unwrap();
        assert_eq!(
            date.timezone,
            Some(TimeZone::Offset {
                hours: 5,
                minutes: 45
            })
        );
    }

    #[test]
    fn test_duration_encode_empty() {
        let duration = Duration::default();
        assert_eq!(duration.encode().unwrap(), "P");
    }

    #[test]
    fn test_recurring_multiple_slashes_in_anchor() {
        let date = DateRepr::decode("R/+2024-01-01/+2024-12-31/P1Y").unwrap();
        match date {
            DateRepr::Recurring(rec) => {
                assert_eq!(rec.count, None);
                match rec.anchor {
                    DateOrDateRange::DateRange(_) => {}
                    _ => panic!("Expected DateRange anchor"),
                }
            }
            _ => panic!("Expected Recurring variant"),
        }
    }

    #[test]
    fn test_date_range_encode_all_variants() {
        let r1 = DateRange::Closed {
            start: SimpleDate {
                year: 2024,
                month: Some(1),
                day: Some(1),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
            end: SimpleDate {
                year: 2024,
                month: Some(12),
                day: Some(31),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
        };
        assert!(r1.encode().is_ok());

        let r2 = DateRange::ClosedWithDuration {
            start: SimpleDate {
                year: 2024,
                month: Some(1),
                day: Some(1),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
            duration: Duration {
                years: Some(1),
                months: None,
                days: None,
                hours: None,
                minutes: None,
                seconds: None,
            },
        };
        assert!(r2.encode().is_ok());

        let r3 = DateRange::OpenEndedBefore {
            end: SimpleDate {
                year: 2024,
                month: Some(12),
                day: Some(31),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
        };
        assert!(r3.encode().is_ok());

        let r4 = DateRange::OpenEndedAfter {
            start: SimpleDate {
                year: 2024,
                month: Some(1),
                day: Some(1),
                hour: None,
                minute: None,
                second: None,
                timezone: None,
                approximate: false,
            },
        };
        assert!(r4.encode().is_ok());
    }
}
