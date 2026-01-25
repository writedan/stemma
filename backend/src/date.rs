use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::num::ParseIntError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DateError {
    InvalidYear(String),
    InvalidMonth(String),
    InvalidDay(String),
    InvalidHour(String),
    InvalidMinute(String),
    InvalidSecond(String),
    InvalidTimezone(String),
    InvalidTimezoneHoursOffset(String),
    InvalidTimezoneMinutesOffset(String),
    InvalidDateDesignator(String),
    InvalidTimeDesignator(String),
    UnexpectedTrailingInput(String),
    InvalidDateRangeFormat(String),
    InvalidRecurringDate(String),
    InvalidRecurrenceCount(String),
    NumberParseError(String),
    DurationMustStartWithP,
    InsufficientLength(String),
    BothSidesEmpty,
}

impl std::fmt::Display for DateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DateError::InvalidYear(s) => write!(f, "Invalid year: {}", s),
            DateError::InvalidMonth(s) => write!(f, "Invalid month: {}", s),
            DateError::InvalidDay(s) => write!(f, "Invalid day: {}", s),
            DateError::InvalidHour(s) => write!(f, "Invalid hour: {}", s),
            DateError::InvalidMinute(s) => write!(f, "Invalid minute: {}", s),
            DateError::InvalidSecond(s) => write!(f, "Invalid second: {}", s),
            DateError::InvalidTimezone(s) => write!(f, "Invalid timezone: {}", s),
            DateError::InvalidTimezoneHoursOffset(s) => {
                write!(f, "Invalid timezone hours offset: {}", s)
            }
            DateError::InvalidTimezoneMinutesOffset(s) => {
                write!(f, "Invalid timezone minutes offset: {}", s)
            }
            DateError::InvalidDateDesignator(s) => write!(f, "Invalid date designator: {}", s),
            DateError::InvalidTimeDesignator(s) => write!(f, "Invalid time designator: {}", s),
            DateError::UnexpectedTrailingInput(s) => write!(f, "Unexpected trailing input: {}", s),
            DateError::InvalidDateRangeFormat(s) => write!(f, "Invalid date range format: {}", s),
            DateError::InvalidRecurringDate(s) => write!(f, "Invalid recurring date: {}", s),
            DateError::InvalidRecurrenceCount(s) => write!(f, "Invalid recurrence count: {}", s),
            DateError::NumberParseError(s) => write!(f, "Number parse error: {}", s),
            DateError::DurationMustStartWithP => write!(f, "Duration must start with 'P'"),
            DateError::InsufficientLength(s) => write!(f, "Insufficient length: {}", s),
            DateError::BothSidesEmpty => write!(f, "Both sides of date range are empty"),
        }
    }
}

impl std::error::Error for DateError {}

impl From<ParseIntError> for DateError {
    fn from(e: ParseIntError) -> Self {
        DateError::NumberParseError(e.to_string())
    }
}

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
                DateRepr::decode(value).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_str(DateVisitor)
    }
}

trait Encodeable {
    fn encode(&self) -> Result<String, DateError>;
    fn decode(_: &str) -> Result<Self, DateError>
    where
        Self: Sized;
}

impl Encodeable for SimpleDate {
    fn decode(s: &str) -> Result<Self, DateError> {
        let mut rest = s;

        let mut approximate = false;
        if let Some(r) = rest.strip_prefix('A') {
            approximate = true;
            rest = r;
        }

        if rest.len() < 5 {
            return Err(DateError::InsufficientLength(format!(
                "Year requires 5 characters, got {}",
                rest.len()
            )));
        }

        let year: i32 = rest[..5]
            .parse()
            .map_err(|_| DateError::InvalidYear(rest[..5].to_string()))?;
        rest = &rest[5..];

        let mut month = None;
        let mut day = None;
        let mut hour = None;
        let mut minute = None;
        let mut second = None;
        let mut timezone = None;

        if let Some(r) = rest.strip_prefix('-') {
            if r.len() < 2 {
                return Err(DateError::InsufficientLength(
                    "Month requires 2 characters".to_string(),
                ));
            }

            let m: u8 = r[..2]
                .parse()
                .map_err(|_| DateError::InvalidMonth(r[..2].to_string()))?;
            month = Some(m);
            rest = &r[2..];

            if let Some(r) = rest.strip_prefix('-') {
                if r.len() < 2 {
                    return Err(DateError::InsufficientLength(
                        "Day requires 2 characters".to_string(),
                    ));
                }

                let d: u8 = r[..2]
                    .parse()
                    .map_err(|_| DateError::InvalidDay(r[..2].to_string()))?;
                day = Some(d);
                rest = &r[2..];

                if let Some(r) = rest.strip_prefix('T') {
                    if r.len() < 2 {
                        return Err(DateError::InsufficientLength(
                            "Hour requires 2 characters".to_string(),
                        ));
                    }

                    let h: u8 = r[..2]
                        .parse()
                        .map_err(|_| DateError::InvalidHour(r[..2].to_string()))?;
                    hour = Some(h);
                    rest = &r[2..];

                    if let Some(r) = rest.strip_prefix(':') {
                        if r.len() < 2 {
                            return Err(DateError::InsufficientLength(
                                "Minute requires 2 characters".to_string(),
                            ));
                        }

                        let min: u8 = r[..2]
                            .parse()
                            .map_err(|_| DateError::InvalidMinute(r[..2].to_string()))?;
                        minute = Some(min);
                        rest = &r[2..];

                        if let Some(r) = rest.strip_prefix(':') {
                            if r.len() < 2 {
                                return Err(DateError::InsufficientLength(
                                    "Second requires 2 characters".to_string(),
                                ));
                            }

                            let sec: u8 = r[..2]
                                .parse()
                                .map_err(|_| DateError::InvalidSecond(r[..2].to_string()))?;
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
                                _ => return Err(DateError::InvalidTimezone(rest.to_string())),
                            };

                            let tz = &rest[1..];

                            if tz.len() < 2 {
                                return Err(DateError::InsufficientLength(
                                    "Timezone hours require 2 characters".to_string(),
                                ));
                            }

                            let hh: i8 = tz[..2].parse().map_err(|_| {
                                DateError::InvalidTimezoneHoursOffset(tz[..2].to_string())
                            })?;

                            let mut mm: i8 = 0;
                            let mut consumed = 2;

                            if let Some(r) = tz.get(2..)
                                && let Some(r2) = r.strip_prefix(':')
                            {
                                if r2.len() < 2 {
                                    return Err(DateError::InsufficientLength(
                                        "Timezone minutes require 2 characters".to_string(),
                                    ));
                                }

                                mm = r2[..2].parse().map_err(|_| {
                                    DateError::InvalidTimezoneMinutesOffset(r2[..2].to_string())
                                })?;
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

    fn encode(&self) -> Result<String, DateError> {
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
    fn encode(&self) -> Result<String, DateError> {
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

    fn decode(s: &str) -> Result<Self, DateError> {
        fn parse_date_part(s: &str, duration: &mut Duration) -> Result<(), DateError> {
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
                        _ => return Err(DateError::InvalidDateDesignator(ch.to_string())),
                    }
                    num_str.clear();
                }
            }

            Ok(())
        }

        fn parse_time_part(s: &str, duration: &mut Duration) -> Result<(), DateError> {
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
                        _ => return Err(DateError::InvalidTimeDesignator(ch.to_string())),
                    }
                    num_str.clear();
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
    fn decode(s: &str) -> Result<Self, DateError> {
        let parts: Vec<&str> = s.split('/').collect();

        if parts.len() != 2 {
            return Err(DateError::InvalidDateRangeFormat(format!(
                "Expected 2 parts separated by '/', got {}",
                parts.len()
            )));
        }

        let left = parts[0];
        let right = parts[1];

        match (left.is_empty(), right.is_empty()) {
            (true, false) => {
                let end = SimpleDate::decode(right)?;
                Ok(DateRange::OpenEndedBefore { end })
            }

            (false, true) => {
                let start = SimpleDate::decode(left)?;
                Ok(DateRange::OpenEndedAfter { start })
            }

            (false, false) => {
                let start = SimpleDate::decode(left)?;

                if right.starts_with('P') {
                    let duration = Duration::decode(right)?;
                    Ok(DateRange::ClosedWithDuration { start, duration })
                } else {
                    let end = SimpleDate::decode(right)?;
                    Ok(DateRange::Closed { start, end })
                }
            }

            (true, true) => Err(DateError::BothSidesEmpty),
        }
    }

    fn encode(&self) -> Result<String, DateError> {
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
    fn decode(s: &str) -> Result<Self, DateError> {
        if s.contains("/") {
            Ok(DateOrDateRange::DateRange(DateRange::decode(s)?))
        } else {
            Ok(DateOrDateRange::Date(SimpleDate::decode(s)?))
        }
    }

    fn encode(&self) -> Result<String, DateError> {
        match self {
            DateOrDateRange::Date(date) => date.encode(),
            DateOrDateRange::DateRange(range) => range.encode(),
        }
    }
}

impl Encodeable for DateRepr {
    fn decode(s: &str) -> Result<Self, DateError> {
        // ---- Recurring ----
        if let Some(rest) = s.strip_prefix('R') {
            let parts = rest.split('/').collect::<Vec<_>>();

            if parts.len() < 3 {
                return Err(DateError::InvalidRecurringDate(format!(
                    "Expected at least 3 parts, got {}",
                    parts.len()
                )));
            }

            let count = if parts[0].is_empty() {
                None
            } else {
                Some(
                    parts[0]
                        .parse::<u32>()
                        .map_err(|_| DateError::InvalidRecurrenceCount(parts[0].to_string()))?,
                )
            };

            let duration_str = parts[parts.len() - 1];
            let anchor_str = parts[1..parts.len() - 1].join("/");

            let anchor = DateOrDateRange::decode(&anchor_str)?;
            let interval = Duration::decode(duration_str)?;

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

    fn encode(&self) -> Result<String, DateError> {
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
        assert!(SimpleDate::decode("+2024-13").is_err());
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
        let date = Date::decode("R5/+2024-01-01/P1M").unwrap();
        match date {
            Date::Recurring(ref rec) => {
                assert_eq!(rec.count, Some(5));
                assert_eq!(rec.interval.months, Some(1));
            }
            _ => panic!("Expected Recurring variant"),
        }
        assert_eq!(date.encode().unwrap(), "R5/+2024-01-01/P1M");
    }

    #[test]
    fn test_recurring_date_without_count() {
        let date = Date::decode("R/+2024-01-01/P7D").unwrap();
        match date {
            Date::Recurring(rec) => {
                assert_eq!(rec.count, None);
            }
            _ => panic!("Expected Recurring variant"),
        }
    }

    #[test]
    fn test_recurring_date_with_range_anchor() {
        let date = Date::decode("R3/+2024-01-01/+2024-01-07/P1M").unwrap();
        match date {
            Date::Recurring(rec) => {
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
        assert!(Date::decode("R5/+2024-01-01").is_err());
    }

    #[test]
    fn test_date_simple() {
        let date = Date::decode("+2024-03-15").unwrap();
        match date {
            Date::Simple(ref simple) => {
                assert_eq!(simple.year, 2024);
            }
            _ => panic!("Expected Simple variant"),
        }
        assert_eq!(date.encode().unwrap(), "+2024-03-15");
    }

    #[test]
    fn test_date_range() {
        let date = Date::decode("+2024-01-01/+2024-12-31").unwrap();
        match date {
            Date::Range(_) => {}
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
        let decoded = Date::decode(original).unwrap();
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
}
