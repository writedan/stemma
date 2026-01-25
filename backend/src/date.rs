use serde::{Serialize, Deserialize};
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeZone {
    Local,
    Utc,
    Offset {
        hours: i8,
        minutes: i8
    }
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
    pub approximate: bool
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Duration {
    pub years: Option<u32>,
    pub months: Option<u32>,
    pub days: Option<u32>,
    pub hours: Option<u32>,
    pub minutes: Option<u32>,
    pub seconds: Option<u32>
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateRange {
    Closed {
        start: SimpleDate,
        end: SimpleDate
    },

    ClosedWithDuration {
        start: SimpleDate,
        duration: Duration
    },

    OpenEndedBefore {
        end: SimpleDate
    },

    OpenEndedAfter {
        start: SimpleDate
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateOrDateRange {
    Date(SimpleDate),
    DateRange(DateRange)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringDate {
    pub count: Option<u32>,
    pub anchor: DateOrDateRange,
    pub interval: Duration
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Date {
    Simple(SimpleDate),
    Range(DateRange),
    Recurring(RecurringDate)
}

trait Encodeable {
    fn encode(&self) -> Result<String, String>;
    fn decode(_: &str) -> Result<Self, String> where Self: Sized;
}

impl Encodeable for SimpleDate {
    fn decode(s: &str) -> Result<Self, String> {
        let mut rest = s;

        let mut approximate = false;
        if let Some(r) = rest.strip_prefix('A') {
            approximate = true;
            rest = r;
        }

        if rest.len() < 5 {
            return Err("invalid year".into());
        }

        let year: i32 = rest[..5]
            .parse()
            .map_err(|_| "invalid year".to_string())?;
        rest = &rest[5..];

        let mut month = None;
        let mut day = None;
        let mut hour = None;
        let mut minute = None;
        let mut second = None;
        let mut timezone = None;

        if let Some(r) = rest.strip_prefix('-') {
            if r.len() < 2 {
                return Err("invalid month".into());
            }

            let m: u8 = r[..2]
                .parse()
                .map_err(|_| "invalid month".to_string())?;
            month = Some(m);
            rest = &r[2..];

            if let Some(r) = rest.strip_prefix('-') {
                if r.len() < 2 {
                    return Err("invalid day".into());
                }

                let d: u8 = r[..2]
                    .parse()
                    .map_err(|_| "invalid day".to_string())?;
                day = Some(d);
                rest = &r[2..];

                if let Some(r) = rest.strip_prefix('T') {
                    if r.len() < 2 {
                        return Err("invalid hour".into());
                    }

                    let h: u8 = r[..2]
                        .parse()
                        .map_err(|_| "invalid hour".to_string())?;
                    hour = Some(h);
                    rest = &r[2..];

                    if let Some(r) = rest.strip_prefix(':') {
                        if r.len() < 2 {
                            return Err("invalid minute".into());
                        }

                        let min: u8 = r[..2]
                            .parse()
                            .map_err(|_| "invalid minute".to_string())?;
                        minute = Some(min);
                        rest = &r[2..];

                        if let Some(r) = rest.strip_prefix(':') {
                            if r.len() < 2 {
                                return Err("invalid second".into());
                            }

                            let sec: u8 = r[..2]
                                .parse()
                                .map_err(|_| "invalid second".to_string())?;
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
                                _ => return Err("invalid timezone".into()),
                            };

                            let tz = &rest[1..];

                            if tz.len() < 2 {
                                return Err("invalid timezone hours".into());
                            }

                            let hh: i8 = tz[..2]
                                .parse()
                                .map_err(|_| "invalid timezone hours".to_string())?;

                            let mut mm: i8 = 0;
                            let mut consumed = 2;

                            if let Some(r) = tz.get(2..) {
                                if let Some(r2) = r.strip_prefix(':') {
                                    if r2.len() < 2 {
                                        return Err("invalid timezone minutes".into());
                                    }

                                    mm = r2[..2]
                                        .parse()
                                        .map_err(|_| "invalid timezone minutes".to_string())?;
                                    consumed += 3; // ':' + 2 digits
                                }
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
            return Err(format!("unexpected trailing input: {rest}"));
        }

        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            timezone,
            approximate
        })
    }

    fn encode(&self) -> Result<String, String> {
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
    fn encode(&self) -> Result<String, String> {
        let mut s = String::new();
        s.push_str("P");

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
            s.push_str("T");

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

    fn decode(s: &str) -> Result<Self, String> {
        fn parse_date_part(s: &str, duration: &mut Duration) -> Result<(), String> {
            let mut num_str = String::new();
            
            for ch in s.chars() {
                if ch.is_ascii_digit() {
                    num_str.push(ch);
                } else {
                    if !num_str.is_empty() {
                        let value = num_str.parse::<u32>()
                            .map_err(|e| format!("Failed to parse number: {}", e))?;
                        
                        match ch {
                            'Y' => duration.years = Some(value),
                            'M' => duration.months = Some(value),
                            'D' => duration.days = Some(value),
                            _ => return Err(format!("Invalid date designator: {}", ch)),
                        }
                        num_str.clear();
                    }
                }
            }
            
            Ok(())
        }

        fn parse_time_part(s: &str, duration: &mut Duration) -> Result<(), String> {
            let mut num_str = String::new();
            
            for ch in s.chars() {
                if ch.is_ascii_digit() || ch == '.' {
                    num_str.push(ch);
                } else {
                    if !num_str.is_empty() {
                        let value = num_str.parse::<u32>()
                            .map_err(|e| format!("Failed to parse number: {}", e))?;
                        
                        match ch {
                            'H' => duration.hours = Some(value),
                            'M' => duration.minutes = Some(value),
                            'S' => duration.seconds = Some(value),
                            _ => return Err(format!("Invalid time designator: {}", ch)),
                        }
                        num_str.clear();
                    }
                }
            }
            
            Ok(())
        }

        if !s.starts_with('P') {
            return Err("Duration must start with 'P'".to_string());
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
    fn decode(s: &str) -> Result<Self, String> {
        let parts: Vec<&str> = s.split('/').collect();

        if parts.len() != 2 {
            return Err("Invalid DateRange format".into());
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

            (true, true) => Err("Invalid DateRange: both sides empty".into()),
        }
    }

    fn encode(&self) -> Result<String, String> {
        match self {
            DateRange::Closed { start, end } => Ok(format!("{}/{}", start.encode()?, end.encode()?)),
            DateRange::ClosedWithDuration { start, duration } => Ok(format!("{}/{}", start.encode()?, duration.encode()?)),
            DateRange::OpenEndedBefore { end } => Ok(format!("/{}", end.encode()?)),
            DateRange::OpenEndedAfter { start } => Ok(format!("{}/", start.encode()?))
        }
    }
}

impl Encodeable for DateOrDateRange {
    fn decode(s: &str) -> Result<Self, String> {
        if (s.contains("/")) {
            Ok(DateOrDateRange::DateRange(DateRange::decode(s)?))
        } else {
            Ok(DateOrDateRange::Date(SimpleDate::decode(s)?))
        }
    }

    fn encode(&self) -> Result<String, String> {
        match self {
            DateOrDateRange::Date(date) => date.encode(),
            DateOrDateRange::DateRange(range) => range.encode()
        }
    }
}

impl Encodeable for Date {
    fn decode(s: &str) -> Result<Self, String> {
        // ---- Recurring ----
        if let Some(rest) = s.strip_prefix('R') {
            let mut parts = rest.split('/').collect::<Vec<_>>();

            if parts.len() < 3 {
                return Err("Invalid recurring date".into());
            }

            let count = if parts[0].is_empty() {
                None
            } else {
                Some(parts[0].parse::<u32>()
                    .map_err(|_| "Invalid recurrence count".to_string())?)
            };

            let anchor_str = parts[1];
            let duration_str = parts[2];

            let anchor = DateOrDateRange::decode(anchor_str)?;
            let interval = Duration::decode(duration_str)?;

            return Ok(Date::Recurring(RecurringDate {
                count,
                anchor,
                interval,
            }));
        }

        // ---- Range ----
        if s.contains('/') {
            return Ok(Date::Range(DateRange::decode(s)?));
        }

        // ---- Simple ----
        let date = SimpleDate::decode(s)?;
        Ok(Date::Simple(date))
    }

    fn encode(&self) -> Result<String, String> {
        match self {
            Date::Simple(instant) => instant.encode(),
            Date::Range(range) => range.encode(),
            Date::Recurring(date) => {
                let mut s = String::new();
                if (date.count.is_some()) {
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