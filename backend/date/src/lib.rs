/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::num::ParseIntError;
use thiserror::Error;

#[cfg(test)]
mod tests;

#[derive(Error, Debug)]
pub enum DateError {
    #[error("Year requires 5 characters, got '{0}'")]
    YearLengthInvalid(String),

    #[error("Month requires 2 characters, got '{0}'")]
    MonthLengthInvalid(String),

    #[error("Day requires 2 characters, got '{0}'")]
    DayLengthInvalid(String),

    #[error("Hour requires 2 characters, got '{0}'")]
    HourLengthInvalid(String),

    #[error("Minute requires 2 characters, got '{0}'")]
    MinuteLengthInvalid(String),

    #[error("Second requires 2 characters, got '{0}'")]
    SecondLengthInvalid(String),

    #[error("Timezone hours require 2 characters, got '{0}'")]
    TimezoneHoursLengthInvalid(String),

    #[error("Timezone minutes require 2 characters, got '{0}'")]
    TimezoneMinutesLengthInvalid(String),

    #[error("Invalid timezone: {0}")]
    InvalidTimezone(String),

    #[error("Unexpected trailing input: {0}")]
    UnexpectedTrailingInput(String),

    #[error("Failed to parse date year")]
    YearParseError(#[source] ParseIntError),

    #[error("Failed to parse date month")]
    MonthParseError(#[source] ParseIntError),

    #[error("Failed to parse date day")]
    DayParseError(#[source] ParseIntError),

    #[error("Failed to parse date hour")]
    HourParseError(#[source] ParseIntError),

    #[error("Failed to parse date minute")]
    MinuteParseError(#[source] ParseIntError),

    #[error("Failed to parse date second")]
    SecondParseError(#[source] ParseIntError),

    #[error("Failed to parse date timezone hour offset")]
    TimezoneHourParseError(#[source] ParseIntError),

    #[error("Failed to parse date timezone minute offset")]
    TimezoneMinuteParseError(#[source] ParseIntError),

    #[error("Duration must begin with P")]
    DurationMustStartWithP,

    #[error("Invalid date designator: {0}")]
    InvalidDateDesignator(char),

    #[error("Received date designator '{0}' on empty value")]
    DateDesignatorOnEmptyValue(char),

    #[error("Invalid time designator: {0}")]
    InvalidTimeDesignator(char),

    #[error("Received time designator '{0}' on empty value")]
    TimeDesignatorOnEmptyValue(char),

    #[error("Failed to parse duration value")]
    DurationParseError(#[source] ParseIntError),

    #[error("Expected 2 parts separated by '/', found {0}")]
    InvalidDateRangeParts(usize),

    #[error("Both sides of date range are empty")]
    EmptyDateRange,

    #[error("Failed to decode component date while decoding open ended before date range")]
    OpenEndedBeforeDateError(#[source] Box<DateError>),

    #[error("Failed to decode component date while decoding open ended after date range")]
    OpenEndedAfterDateError(#[source] Box<DateError>),

    #[error("Failed to decode left component date while decoding closed date range")]
    ClosedDateRangeLeftError(#[source] Box<DateError>),

    #[error("Failed to decond right component date while decoding closed date range")]
    ClosedDateRangeRightError(#[source] Box<DateError>),

    #[error("Failed to decode component duration while decoding closed date range")]
    ClosedDateRangeDurationError(#[source] Box<DateError>),

    #[error("Failed to decode date range while decoding <Date|DateRange>")]
    DateRangeDecodeError(#[source] Box<DateError>),

    #[error("Failed to decode simple date while decoding <Date|DateRange>")]
    SimpleDateDecodeError(#[source] Box<DateError>),

    #[error("Expected at least 3 parts, found {0}")]
    InvalidRecurringParts(usize),

    #[error("Failed to parse recurrence count")]
    RecurrenceCountParseError(#[source] ParseIntError),

    #[error("Failed to decode recurrence anchor")]
    RecurrenceAnchorError(#[source] Box<DateError>),

    #[error("Failed to decode recurrence interval")]
    RecurrenceIntervalError(#[source] Box<DateError>),

    #[error("Year 0 does not exist")]
    YearZeroDoesNotExist,

    #[error("Month must be in [1, 12], got {0}")]
    InvalidMonth(u8),

    #[error("Day must be in [1, 31], got {0}")]
    InvalidDay(u8),

    #[error("Invalid calendar date: {0:04}-{1:02}-{2:02}")]
    InvalidCalendarDate(i32, u8, u8),

    #[error("Hour must be in [0, 23], got {0}")]
    InvalidHour(u8),

    #[error("Minute must be in [0, 59], got {0}")]
    InvalidMinute(u8),

    #[error("Second must be in [0, 59], got {0}")]
    InvalidSecond(u8),

    #[error("Timezone hour offset must be in [-23, 23], got {0}")]
    InvalidTimezoneHourOffset(i8),

    #[error("Timezone minute offset must be in [-59, 59], got {0}")]
    InvalidTimezoneMinuteOffset(i8),

    #[error("Requested days in month {0} for year {1}")]
    InvalidMonthForDaysCalculation(u8, i32),

    #[error("Duration must specify at least one component")]
    EmptyDuration,

    #[error("Recurring count must be > 0 if specified, got {0}")]
    InvalidRecurringCount(String),

    #[error("Failed to parse date: {0}")]
    DateParseError(String, #[source] Box<DateError>),

    #[error("Failed to parse date: {0}")]
    DateValidationError(String, #[source] Box<DateError>),
}

pub type Result<T> = std::result::Result<T, DateError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TimeZone {
    #[default]
    Local,
    Utc,
    Offset {
        hours: i8,
        minutes: i8,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SimpleDate {
    pub year: i32,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
    pub timezone: TimeZone,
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
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let encoded = self.encode().map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&encoded)
    }
}

impl<'de> Deserialize<'de> for DateRepr {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DateVisitor;

        impl<'de> Visitor<'de> for DateVisitor {
            type Value = DateRepr;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a string representing a date in a modified GEDCOM X format")
            }

            fn visit_str<E>(self, value: &str) -> std::result::Result<DateRepr, E>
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
            return Err(DateError::YearLengthInvalid(rest.to_string()));
        }

        let year: i32 = rest[..5].parse().map_err(DateError::YearParseError)?;
        rest = &rest[5..];

        let mut month = None;
        let mut day = None;
        let mut hour = None;
        let mut minute = None;
        let mut second = None;
        let mut timezone = TimeZone::Local;

        if let Some(r) = rest.strip_prefix('-') {
            if r.len() < 2 {
                return Err(DateError::MonthLengthInvalid(r.to_string()));
            }

            let m: u8 = r[..2].parse().map_err(DateError::MonthParseError)?;
            month = Some(m);
            rest = &r[2..];

            if let Some(r) = rest.strip_prefix('-') {
                if r.len() < 2 {
                    return Err(DateError::DayLengthInvalid(r.to_string()));
                }

                let d: u8 = r[..2].parse().map_err(DateError::DayParseError)?;
                day = Some(d);
                rest = &r[2..];

                if let Some(r) = rest.strip_prefix('T') {
                    if r.len() < 2 {
                        return Err(DateError::HourLengthInvalid(r.to_string()));
                    }

                    let h: u8 = r[..2].parse().map_err(DateError::HourParseError)?;
                    hour = Some(h);
                    rest = &r[2..];

                    if let Some(r) = rest.strip_prefix(':') {
                        if r.len() < 2 {
                            return Err(DateError::MinuteLengthInvalid(r.to_string()));
                        }

                        let min: u8 = r[..2].parse().map_err(DateError::MinuteParseError)?;
                        minute = Some(min);
                        rest = &r[2..];

                        if let Some(r) = rest.strip_prefix(':') {
                            if r.len() < 2 {
                                return Err(DateError::SecondLengthInvalid(r.to_string()));
                            }

                            let sec: u8 = r[..2].parse().map_err(DateError::SecondParseError)?;
                            second = Some(sec);
                            rest = &r[2..];
                        }
                    }

                    if !rest.is_empty() {
                        if rest == "Z" {
                            timezone = TimeZone::Utc;
                            rest = "";
                        } else {
                            let sign = match rest.chars().next() {
                                Some('+') => 1,
                                Some('-') => -1,
                                _ => return Err(DateError::InvalidTimezone(rest.to_string())),
                            };

                            let tz = &rest[1..];

                            if tz.len() < 2 {
                                return Err(DateError::TimezoneHoursLengthInvalid(tz.to_string()));
                            }

                            let hh: i8 =
                                tz[..2].parse().map_err(DateError::TimezoneHourParseError)?;

                            let mut mm: i8 = 0;
                            let mut consumed = 2;

                            if let Some(r) = tz.get(2..)
                                && let Some(r2) = r.strip_prefix(':')
                            {
                                if r2.len() < 2 {
                                    return Err(DateError::TimezoneMinutesLengthInvalid(
                                        r2.to_string(),
                                    ));
                                }

                                mm = r2[..2]
                                    .parse()
                                    .map_err(DateError::TimezoneMinuteParseError)?;
                                consumed += 3; // ':' + 2 digits
                            }

                            if sign == -1 && hh == 0 {
                                return Err(DateError::InvalidTimezone(format!(
                                    "{}{:02}{:02}",
                                    sign, hh, mm
                                )));
                            }

                            timezone = TimeZone::Offset {
                                hours: sign * hh,
                                minutes: sign * mm,
                            };

                            rest = &rest[(1 + consumed)..];
                        }
                    }
                }
            }
        }

        if !rest.is_empty() {
            return Err(DateError::UnexpectedTrailingInput(rest.to_string()));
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

                    match self.timezone {
                        TimeZone::Local => {}
                        TimeZone::Utc => s.push('Z'),
                        TimeZone::Offset { hours, minutes } => {
                            let sign = if hours >= 0 { '+' } else { '-' };
                            let hh = hours.abs();
                            let mm = minutes.abs();

                            s.push_str(&format!("{}{:02}:{:02}", sign, hh, mm));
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
                    let value = num_str
                        .parse::<u32>()
                        .map_err(DateError::DurationParseError)?;
                    match ch {
                        'Y' => duration.years = Some(value),
                        'M' => duration.months = Some(value),
                        'D' => duration.days = Some(value),
                        _ => return Err(DateError::InvalidDateDesignator(ch)),
                    }
                    num_str.clear();
                } else {
                    return Err(DateError::DateDesignatorOnEmptyValue(ch));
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
                    let value = num_str
                        .parse::<u32>()
                        .map_err(DateError::DurationParseError)?;

                    match ch {
                        'H' => duration.hours = Some(value),
                        'M' => duration.minutes = Some(value),
                        'S' => duration.seconds = Some(value),
                        _ => return Err(DateError::InvalidTimeDesignator(ch)),
                    }
                    num_str.clear();
                } else {
                    return Err(DateError::TimeDesignatorOnEmptyValue(ch));
                }
            }

            Ok(())
        }

        if !s.starts_with('P') {
            return Err(DateError::DurationMustStartWithP);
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
            return Err(DateError::InvalidDateRangeParts(parts.len()));
        }

        let left = parts[0];
        let right = parts[1];

        match (left.is_empty(), right.is_empty()) {
            (true, false) => {
                let end = SimpleDate::decode(right)
                    .map_err(|e| DateError::OpenEndedBeforeDateError(Box::new(e)))?;
                Ok(DateRange::OpenEndedBefore { end })
            }

            (false, true) => {
                let start = SimpleDate::decode(left)
                    .map_err(|e| DateError::OpenEndedAfterDateError(Box::new(e)))?;
                Ok(DateRange::OpenEndedAfter { start })
            }

            (false, false) => {
                let start = SimpleDate::decode(left)
                    .map_err(|e| DateError::ClosedDateRangeLeftError(Box::new(e)))?;

                if right.starts_with('P') {
                    let duration = Duration::decode(right)
                        .map_err(|e| DateError::ClosedDateRangeDurationError(Box::new(e)))?;
                    Ok(DateRange::ClosedWithDuration { start, duration })
                } else {
                    let end = SimpleDate::decode(right)
                        .map_err(|e| DateError::ClosedDateRangeRightError(Box::new(e)))?;
                    Ok(DateRange::Closed { start, end })
                }
            }

            (true, true) => Err(DateError::EmptyDateRange),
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
            Ok(DateOrDateRange::DateRange(DateRange::decode(s).map_err(
                |e| DateError::DateRangeDecodeError(Box::new(e)),
            )?))
        } else {
            Ok(DateOrDateRange::Date(SimpleDate::decode(s).map_err(
                |e| DateError::SimpleDateDecodeError(Box::new(e)),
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
                return Err(DateError::InvalidRecurringParts(parts.len()));
            }

            let count = if parts[0].is_empty() {
                None
            } else {
                Some(
                    parts[0]
                        .parse::<u32>()
                        .map_err(DateError::RecurrenceCountParseError)?,
                )
            };

            let duration_str = parts[parts.len() - 1];
            let anchor_str = parts[1..parts.len() - 1].join("/");

            let anchor = DateOrDateRange::decode(&anchor_str)
                .map_err(|e| DateError::RecurrenceAnchorError(Box::new(e)))?;
            let interval = Duration::decode(duration_str)
                .map_err(|e| DateError::RecurrenceIntervalError(Box::new(e)))?;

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
        _ => unreachable!(),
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
        return Err(DateError::EmptyDuration);
    }

    Ok(())
}

fn verify_simple(instant: &SimpleDate) -> Result<()> {
    if instant.year == 0 {
        return Err(DateError::YearZeroDoesNotExist);
    }

    if let Some(month) = instant.month
        && !(1..=12).contains(&month)
    {
        return Err(DateError::InvalidMonth(month));
    }

    if let Some(day) = instant.day {
        if !(1..=31).contains(&day) {
            return Err(DateError::InvalidDay(day));
        }

        if let Some(month) = instant.month {
            let max = days_in_month(instant.year, month)?;
            if day > max {
                return Err(DateError::InvalidCalendarDate(instant.year, month, day));
            }
        }
    }

    if let Some(hour) = instant.hour
        && !(0..=23).contains(&hour)
    {
        return Err(DateError::InvalidHour(hour));
    }

    if let Some(minute) = instant.minute
        && !(0..=59).contains(&minute)
    {
        return Err(DateError::InvalidMinute(minute));
    }

    if let Some(second) = instant.second
        && !(0..=59).contains(&second)
    {
        return Err(DateError::InvalidSecond(second));
    }

    if let TimeZone::Offset { hours, minutes } = &instant.timezone {
        if !(-23..=23).contains(hours) {
            return Err(DateError::InvalidTimezoneHourOffset(*hours));
        }

        if !(-59..=59).contains(minutes) {
            return Err(DateError::InvalidTimezoneMinuteOffset(*minutes));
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
                return Err(DateError::InvalidRecurringCount(c.to_string()));
            }
        }
    }

    Ok(())
}

#[cfg_attr(not(test), no_panic::no_panic)]
pub fn decode_date(s: &str) -> Result<DateRepr> {
    let date =
        DateRepr::decode(s).map_err(|e| DateError::DateParseError(s.to_string(), Box::new(e)))?;
    verify_date(&date).map_err(|e| DateError::DateValidationError(s.to_string(), Box::new(e)))?;
    Ok(date)
}

#[macro_export]
macro_rules! tz {
    (local) => {
        TimeZone::Local
    };

    (utc) => {
        TimeZone::Utc
    };

    (Local) => {
        TimeZone::Local
    };

    (UTC) => {
        TimeZone::Utc
    };

    (Z) => {
        TimeZone::Utc
    };

    (+ $hours:literal) => {
        TimeZone::Offset {
            hours: $hours,
            minutes: 0,
        }
    };

    (- $hours:literal) => {
        TimeZone::Offset {
            hours: -($hours),
            minutes: 0,
        }
    };

    (+ $hours:literal : $minutes:literal) => {
        TimeZone::Offset {
            hours: $hours,
            minutes: $minutes,
        }
    };
    (- $hours:literal : $minutes:literal) => {
        TimeZone::Offset {
            hours: -($hours),
            minutes: -$minutes,
        }
    };

    (Offset { hours: $h:expr, minutes: $m:expr $(,)? }) => {
        TimeZone::Offset {
            hours: $h,
            minutes: $m,
        }
    };
}

#[macro_export]
macro_rules! simple_date {
    ($year:expr $(, $($rest:tt)* )? ) => {{
        let mut d = SimpleDate::default();
        d.year = $year;

        simple_date!(@process d $($($rest)*)? );

        DateRepr::Simple(d)
    }};

    // field = value
    (@process $d:ident $field:ident = $val:expr $(, $($rest:tt)* )? ) => {
        simple_date!(@set_field $d $field $val);
        simple_date!(@process $d $($($rest)*)? );
    };

    // approximate flag
    (@process $d:ident approximate $(, $($rest:tt)* )? ) => {
        $d.approximate = true;
        simple_date!(@process $d $($($rest)*)? );
    };

    // end of input
    (@process $d:ident ) => {};

    // catch-all for bad syntax
    (@process $d:ident $tt:tt $($rest:tt)* ) => {
        compile_error!("expected `field = value` or `approximate`");
    };

    // ---- field setters ----

    (@set_field $d:ident month $val:expr) => {
        $d.month = Some($val as u8);
    };
    (@set_field $d:ident day $val:expr) => {
        $d.day = Some($val as u8);
    };
    (@set_field $d:ident hour $val:expr) => {
        $d.hour = Some($val as u8);
    };
    (@set_field $d:ident minute $val:expr) => {
        $d.minute = Some($val as u8);
    };
    (@set_field $d:ident second $val:expr) => {
        $d.second = Some($val as u8);
    };
    (@set_field $d:ident timezone $val:expr) => {
        $d.timezone = $val;
    };

    // unknown field
    (@set_field $d:ident $unknown:ident $val:expr) => {
        compile_error!(concat!(
            "unknown field in simple_date: ",
            stringify!($unknown)
        ));
    };
}

#[macro_export]
macro_rules! duration {
    ($($field:ident = $val:expr),* $(,)?) => {{
        let mut d = Duration::default();
        $(
            duration!(@set_field d $field $val);
        )*
        d
    }};

    (@set_field $d:ident years $val:expr) => { $d.years = Some($val as u32); };
    (@set_field $d:ident months $val:expr) => { $d.months = Some($val as u32); };
    (@set_field $d:ident days $val:expr) => { $d.days = Some($val as u32); };
    (@set_field $d:ident hours $val:expr) => { $d.hours = Some($val as u32); };
    (@set_field $d:ident minutes $val:expr) => { $d.minutes = Some($val as u32); };
    (@set_field $d:ident seconds $val:expr) => { $d.seconds = Some($val as u32); };

    (@set_field $d:ident $unknown:ident $val:expr) => {
        compile_error!(concat!("unknown field in duration: ", stringify!($unknown)));
    };
}

#[macro_export]
macro_rules! date_range {
    // DateRange::Closed: start + end
    (start = $start:expr, end = $end:expr $(,)?) => {{
        let start = match $start {
            DateRepr::Simple(d) => d,
            other => panic!("date_range! macro expected start to be a simple date, got {:?}", other),
        };
        let end = match $end {
            DateRepr::Simple(d) => d,
            other => panic!("date_range! macro expected end to be a simple date, got {:?}", other),
        };
        DateRepr::Range(DateRange::Closed { start, end })
    }};

    // DateRange::ClosedWithDuration: start + duration
    (start = $start:expr, duration = $duration:expr $(,)?) => {{
        let start = match $start {
            DateRepr::Simple(d) => d,
            other => panic!("date_range! macro expected start to be a simple date, got {:?}", other),
        };

        DateRepr::Range(DateRange::ClosedWithDuration {
            start,
            duration: $duration,
        })
    }};

    // DateRange::OpenEndedBefore: end
    (end = $end:expr $(,)?) => {{
        let end = match $end {
            DateRepr::Simple(d) => d,
            other => panic!("date_range! macro expected end to be a simple date, got {:?}", other),
        };
        DateRepr::Range(DateRange::OpenEndedBefore { end })
    }};

    // DateRange::OpenEndedAfter: start
    (start = $start:expr $(,)?) => {{
        let start = match $start {
            DateRepr::Simple(d) => d,
            other => panic!("date_range! macro expected start to be a simple date, got {:?}", other),
        };
        DateRepr::Range(DateRange::OpenEndedAfter { start })
    }};

    ($($tt:tt)*) => {
        compile_error!("Invalid syntax for date_range! macro. Use start = ..., end = ... or start = ..., duration = ... etc.")
    };
}

#[macro_export]
macro_rules! recurring_date {
    (anchor = $anchor:expr, interval = $interval:expr $(,)?) => {{
        let anchor = match $anchor {
            DateRepr::Simple(instant) => DateOrDateRange::Date(instant),
            DateRepr::Range(range) => DateOrDateRange::DateRange(range),
            other => panic!("recurring_date! macro expected anchor to be a SimpleDate or DateRange, got {:?}", other),
        };
        let interval = $interval;
        DateRepr::Recurring(RecurringDate { count: None, anchor, interval })
    }};

    (count = $count:expr, anchor = $anchor:expr, interval = $interval:expr $(,)?) => {{
        let count = Some($count as u32);
        let anchor = match $anchor {
            DateRepr::Simple(instant) => DateOrDateRange::Date(instant),
            DateRepr::Range(range) => DateOrDateRange::DateRange(range),
            other => panic!("recurring_date! macro expected anchor to be a SimpleDate or DateRange, got {:?}", other),
        };
        let interval = $interval;
        DateRepr::Recurring(RecurringDate { count, anchor, interval })
    }};

    ($($tt:tt)*) => {
        compile_error!("Invalid syntax for recurring_date! macro. Use `anchor = ..., interval = ...` or `count = ..., anchor = ..., interval = ...`");
    };
}
