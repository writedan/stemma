/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! This library implements a variation on the [GEDCOM X Date Format](https://github.com/FamilySearch/gedcomx/blob/master/specifications/date-format-specification.md).
//!
//! GEDCOM X specifies three types of dates: simple, range, and recurring. Simple dates denote a singular instant in time; ranges denote an interval of time, whether beginning from a particular date, continuing to a particular date, or enclosing the interval betwen two days; and recurring dates denote a simple date or range which repeats every so often, optionally for a certain number of repitions.
//!
//! The particular changes made from the GEDCOM X Format pertain to two details. First, GEDCOM X prescribes that each type of date may be approximate; this library allows any simple date, whether used on its own or in a range or recurrence, to encode its approximation status. This allows for representation not only of "sometime between March and November" but also "between c. March and November" or "between March and c. November". Secondly, GEDCOM X's specification for recurring dates is critically flawed: it presumes that, if a range is specified, the repeating interval is the same as the duration between the two dates. This precludes representation of dates such as "between November and April, repeating each year" which is necessary, for example, for encoding snowbird residence patterns. Instead, recurring dates provide an anchor, which is either a simple date or a date range, and a duration interval between repeats of the date; you may optionally supply a number of repitions, which if omitted implies the recurrence is perpetual. The anchor is used as the first occurence of the date.
//!
//! This crate implements an [`Encodeable`] trait which provides for a [`std::string::String`] representation of a date as well as serialization using the [`serde`] crate. This should be considered best practice for representing the dates in transit or storage.

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::num::ParseIntError;
use thiserror::Error;

#[cfg(test)]
mod tests;

/// A list specifying everything that can go wrong in date parsing.
///
/// This list is meant to be exhaustive.
#[derive(Error, Debug)]
pub enum DateError {
    /// Year did not match the required format `±YYYY`.
    #[error("Year requires 5 characters, got '{0}'")]
    YearLengthInvalid(String),

    /// Month did not match the required format `MM`.
    #[error("Month requires 2 characters, got '{0}'")]
    MonthLengthInvalid(String),

    /// Day did not match the required format `DD`.
    #[error("Day requires 2 characters, got '{0}'")]
    DayLengthInvalid(String),

    /// Hour did not match the required format `hh`.
    #[error("Hour requires 2 characters, got '{0}'")]
    HourLengthInvalid(String),

    /// Minute did not match the required format `mm`.
    #[error("Minute requires 2 characters, got '{0}'")]
    MinuteLengthInvalid(String),

    /// Second did not match the required format `ss`.
    #[error("Second requires 2 characters, got '{0}'")]
    SecondLengthInvalid(String),

    /// Timezone hours offset did not match the required format `hh`.
    #[error("Timezone hours require 2 characters, got '{0}'")]
    TimezoneHoursLengthInvalid(String),

    /// Timezone minutes offset did not match the required format `mm`.
    #[error("Timezone minutes require 2 characters, got '{0}'")]
    TimezoneMinutesLengthInvalid(String),

    /// Timezone offset did not begin with `±`.
    #[error("Invalid timezone: {0}")]
    InvalidTimezone(String),

    /// Date was parsed in entirety but other data was present in its input.
    #[error("Unexpected trailing input: {0}")]
    UnexpectedTrailingInput(String),

    /// Year is not a valid integer.
    #[error("Failed to parse date year")]
    YearParseError(#[source] ParseIntError),

    /// Month is not a valid integer.
    #[error("Failed to parse date month")]
    MonthParseError(#[source] ParseIntError),

    /// Day is not a valid integer.
    #[error("Failed to parse date day")]
    DayParseError(#[source] ParseIntError),

    /// Hour is not a valid integer.
    #[error("Failed to parse date hour")]
    HourParseError(#[source] ParseIntError),

    /// Minute is not a valid integer.
    #[error("Failed to parse date minute")]
    MinuteParseError(#[source] ParseIntError),

    /// Second is not a valid integer.
    #[error("Failed to parse date second")]
    SecondParseError(#[source] ParseIntError),

    /// Timezone hours offset is not a valid integer.
    #[error("Failed to parse date timezone hour offset")]
    TimezoneHourParseError(#[source] ParseIntError),

    /// Timezone minutes offset is not a valid integer.
    #[error("Failed to parse date timezone minute offset")]
    TimezoneMinuteParseError(#[source] ParseIntError),

    /// [`Duration`] was expected but did not begin with `P`.
    #[error("Duration must begin with P")]
    DurationMustStartWithP,

    /// [`Duration`] did not contain a valid date designator of `Y`, `M`, or `D`.
    #[error("Invalid date designator: {0}")]
    InvalidDateDesignator(char),

    /// [`Duration`] was provided a designator of `Y`, `M`, or `D` but the value is empty.
    #[error("Received date designator '{0}' on empty value")]
    DateDesignatorOnEmptyValue(char),

    /// [`Duration`] did not contain a valid time designator of `H`, `M`, or `S`.
    #[error("Invalid time designator: {0}")]
    InvalidTimeDesignator(char),

    /// [`Duration`] was provided a designator of `H`, `M`, or `S` but the value is empty.
    #[error("Received time designator '{0}' on empty value")]
    TimeDesignatorOnEmptyValue(char),

    /// [`Duration`] was formatted correctly but some value is not a valid integer.
    #[error("Failed to parse duration value")]
    DurationParseError(#[source] ParseIntError),

    /// [`DateRange`] was provided more than one part but two at most are possible.
    #[error("Expected 2 parts separated by '/', found {0}")]
    InvalidDateRangeParts(usize),

    /// [`DateRange`] was formatted correctly but had no values.
    #[error("Both sides of date range are empty")]
    EmptyDateRange,

    /// Failed to parse a [`DateRange`] with only `end` provided.
    #[error("Failed to decode component date while decoding open ended before date range")]
    OpenEndedBeforeDateError(#[source] Box<DateError>),

    /// Failed to parse a [`DateRange`] with only `start` provided.
    #[error("Failed to decode component date while decoding open ended after date range")]
    OpenEndedAfterDateError(#[source] Box<DateError>),

    /// Failed to parse the [`SimpleDate`] on the left side of a [`DateRange`].
    #[error("Failed to decode left component date while decoding closed date range")]
    ClosedDateRangeLeftError(#[source] Box<DateError>),

    /// Failed to parse the [`SimpleDate`] on the right side of a [`DateRange`].
    #[error("Failed to decond right component date while decoding closed date range")]
    ClosedDateRangeRightError(#[source] Box<DateError>),

    /// Failed to parse the [`Duration`] on the right side of a [`DateRange`].
    #[error("Failed to decode component duration while decoding closed date range")]
    ClosedDateRangeDurationError(#[source] Box<DateError>),

    /// Failed to parse a [`DateRange`] as `anchor` in a [`RecurringDate`].
    #[error("Failed to decode date range while decoding <Date|DateRange>")]
    DateRangeDecodeError(#[source] Box<DateError>),

    /// Failed to parse a [`SimpleDate`] as `anchor` in a [`RecurringDate`].
    #[error("Failed to decode simple date while decoding <Date|DateRange>")]
    SimpleDateDecodeError(#[source] Box<DateError>),

    /// [`RecurringDate`] was provided more or less than 3 parts.
    #[error("Expected at least 3 parts, found {0}")]
    InvalidRecurringParts(usize),

    /// [`RecurringDate`] had `count` which is not a valid integer.
    #[error("Failed to parse recurrence count")]
    RecurrenceCountParseError(#[source] ParseIntError),

    /// Failed to parse the `anchor` of a [`RecurringDate`].
    #[error("Failed to decode recurrence anchor")]
    RecurrenceAnchorError(#[source] Box<DateError>),

    /// Failed to parse the `interval` of a [`RecurringDate`].
    #[error("Failed to decode recurrence interval")]
    RecurrenceIntervalError(#[source] Box<DateError>),

    /// Date was provided with `±0000` for a year which does not exist on the proleptic Gregorian calendar.
    #[error("Year 0 does not exist")]
    YearZeroDoesNotExist,

    /// Month is outside bounds.
    #[error("Month must be in [1, 12], got {0}")]
    InvalidMonth(u8),

    /// Day is outside bounds.
    #[error("Day must be in [1, 31], got {0}")]
    InvalidDay(u8),

    /// Calendar date does not exist.
    #[error("Invalid calendar date: {0:04}-{1:02}-{2:02}")]
    InvalidCalendarDate(i32, u8, u8),

    /// Hour is outside bounds.
    #[error("Hour must be in [0, 23], got {0}")]
    InvalidHour(u8),

    /// Minute is outside bounds.
    #[error("Minute must be in [0, 59], got {0}")]
    InvalidMinute(u8),

    /// Second is outside bounds.
    #[error("Second must be in [0, 59], got {0}")]
    InvalidSecond(u8),

    /// Timezone hours offset is outside bounds.
    #[error("Timezone hour offset must be in [-23, 23], got {0}")]
    InvalidTimezoneHourOffset(i8),

    /// Timezone minutes offset is outside bounds.
    #[error("Timezone minute offset must be in [-59, 59], got {0}")]
    InvalidTimezoneMinuteOffset(i8),

    /// The provided day does not exist in the given month.
    #[error("Requested days in month {0} for year {1}")]
    InvalidMonthForDaysCalculation(u8, i32),

    /// [`Duration`] was formatted correctly but had no components.
    #[error("Duration must specify at least one component")]
    EmptyDuration,

    /// `count` of [`RecurringDate`] is <= 0.
    #[error("Recurring count must be > 0 if specified, got {0}")]
    InvalidRecurringCount(String),

    /// Generic date parsing error.
    #[error("Failed to parse date: {0}")]
    DateParseError(String, #[source] Box<DateError>),

    /// Generic date validation error.
    #[error("Failed to validate date: {0}")]
    DateValidationError(String, #[source] Box<DateError>),
}

type Result<T> = std::result::Result<T, DateError>;

/// The three types of timezones provided in the GEDCOM X Date Format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TimeZone {
    /// The date is in a local timezone which is not otherwise known or which could not be expressed.
    #[default]
    Local,
    /// The date is denoted in UTC time.
    Utc,
    /// The date is denoted using an offset of hours and minutes. For full specificity perhaps a `seconds` field should be introduced but no use case exists for this at time of writing. `hours` must be in the range [-23, 23] and `minutes` in the range [-59, 59].
    Offset { hours: i8, minutes: i8 },
}

/// Represents a singular instant in time. For example, "2020".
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

/// Represents some duration of time. For example, "5 years".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Duration {
    pub years: Option<u32>,
    pub months: Option<u32>,
    pub days: Option<u32>,
    pub hours: Option<u32>,
    pub minutes: Option<u32>,
    pub seconds: Option<u32>,
}

/// Represents an interval of time, whether bounded or open. All ranges are assumed to be open over the interval [start, end].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateRange {
    /// Represents an interval of time enclosed by two dates. For example, "2020 - 2025".
    Closed { start: SimpleDate, end: SimpleDate },

    /// Represents an interval of time enclosed by a start date and a duration from that date. For example, "5 years after 2020".
    ClosedWithDuration {
        start: SimpleDate,
        duration: Duration,
    },

    /// Represents an interval which is bounded at its end but not the beginning. For example, "before 2020".
    OpenEndedBefore { end: SimpleDate },

    /// Represents an interval which is bounded at its start but not its end. For example, "since 2020".
    OpenEndedAfter { start: SimpleDate },
}

/// Represents either a simple date or a date range. This is only used to encode the anchor of [`RecurringDate`]s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateOrDateRange {
    Date(SimpleDate),
    DateRange(DateRange),
}

/// Represents a date or date range which repeats on the schedule of the specified interval.
///
/// If `count` is specified the anchor repeats only that many times; otherwise is is assumed to be perpetual from the time of the anchor. For example, "every August - June" if given an anchor of the [`DateRange`] "August - June" and a [`Duration`] of "1 year".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringDate {
    pub count: Option<u32>,
    pub anchor: DateOrDateRange,
    pub interval: Duration,
}

/// Represents any of the three date types. This is the type which should be used in other crates.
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

struct ErrorWithChain<'a>(&'a DateError);

impl fmt::Display for ErrorWithChain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.0)?;
        let mut source = std::error::Error::source(self.0);
        while let Some(err) = source {
            write!(f, ": {}", err)?;
            source = std::error::Error::source(err);
        }
        Ok(())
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
                decode_date(value).map_err(|e| de::Error::custom(ErrorWithChain(&e)))
            }
        }

        deserializer.deserialize_str(DateVisitor)
    }
}

/// Provides methods to `encode` and `decode` dates to a [`std::string::String`]
/// representation. This representation is derived from the GEDCOM X Date Format.
///
/// # Formats
///
/// ## [`SimpleDate`]
///
/// ```text
/// [A]±YYYY[-MM[-DD[Thh:[mm[:ss]][±hh[:mm]|Z]]]]
/// ```
///
/// * `A` is present if the date is approximate.
/// * `Z` indicates the time is UTC. If neither an offset nor this designator are present defaults to `TimeZone::Local`.
///
/// ## [`Duration`]
///
/// ```text
/// P[nnnnY][nnM][nnD][T[nnH][nnM][nnS]]
/// ```
///
/// ## [`DateRange`]
///
/// ```text
/// [SimpleDate]/[SimpleDate|Duration]
/// ```
///
/// For open ranges, the corresponding start or end is simply omitted.  
/// If both are missing, this will trigger [`DateError::EmptyDateRange`].
///
/// ## [`RecurringDate`]
///
/// ```text
/// R[n]/SimpleDate|DateRange/Duration
/// ```
pub trait Encodeable {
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
                        'h' => duration.hours = Some(value),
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
fn decode_date(s: &str) -> Result<DateRepr> {
    let date =
        DateRepr::decode(s).map_err(|e| DateError::DateParseError(s.to_string(), Box::new(e)))?;
    verify_date(&date).map_err(|e| DateError::DateValidationError(s.to_string(), Box::new(e)))?;
    Ok(date)
}

/// Creates a [`TimeZone`] but performs no verification the timezone is valid.
///
/// `tz!(local)` produces [`TimeZone::Local`].
///
/// `tz!(utc)` produces [`TimeZone::Utc`].
///
/// `tz!(+hh:mm)` or `tz!(-hh:mm)` produces [`TimeZone::Offset`] with the specified values.
#[macro_export]
macro_rules! tz {
    (local) => {
        TimeZone::Local
    };

    (utc) => {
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

/// Creates a [`DateRepr::Simple`] but performs no verification that the date is valid.
///
/// Minimally `simple_date!(year)` produces an instant with the specified year. Other fields are specified by name, e.g. `simple_date!(2026, month = 1, day = 29)`.
///
/// To specify an approximate date, pass the `approximate` flag: `simple_date!(2026, approximate)`.
#[macro_export]
macro_rules! simple_date {
    ($year:expr $(, $($rest:tt)* )? ) => {{
        let mut d = SimpleDate::default();
        d.year = $year;

        simple_date!(@process d $($($rest)*)? );

        DateRepr::Simple(d)
    }};

    (@process $d:ident $field:ident = $val:expr $(, $($rest:tt)* )? ) => {
        simple_date!(@set_field $d $field $val);
        simple_date!(@process $d $($($rest)*)? );
    };

    (@process $d:ident approximate $(, $($rest:tt)* )? ) => {
        $d.approximate = true;
        simple_date!(@process $d $($($rest)*)? );
    };

    (@process $d:ident ) => {};

    (@process $d:ident $tt:tt $($rest:tt)* ) => {
        compile_error!("expected `field = value` or `approximate`");
    };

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

/// Creates a [`Duration`] but performs no verification that the duration is valid.
///
/// Accepts the named fields `years`, `months`, `days`, `hours`, `minutes`, `seconds`.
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

/// Creates a [`DateRepr::Range`] but performs no verification that the date is valid.
///
/// Requires at least one of `start` or `end` are provided. If `start` is given, `end` may either be a [`DateRepr::Simple`] or [`Duration`].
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

/// Creates a [`DateRepr::Recurring`] but performs no verification that the date is valid.
///
/// Requires that `anchor` and `interval` are named and optionally accepts a `count` field.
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
