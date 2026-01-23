/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 * 
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3.
*/
use serde::{Serialize, Deserialize, Serializer, Deserializer};
use serde::de::{self, Visitor};
use std::fmt;
use chrono::{DateTime, TimeZone, NaiveDate, NaiveDateTime, Utc, Month};
use chrono_tz::Tz;
use std::str::FromStr;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Duration {
    pub years: usize,
    pub months: usize,
    pub days: usize,
    pub hours: usize,
    pub minutes: usize,
    pub seconds: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DateRepr {
    pub timezone: Tz,
    pub year: Option<i32>,
    pub month: Option<Month>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SimpleDate {
    pub date: DateRepr,
    pub approximate: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RangeDate {
    pub start: Option<SimpleDate>,
    pub end: Option<SimpleDate>,
}

#[derive(Debug, Clone)]
pub enum Date {
    Simple(SimpleDate),
    Range(RangeDate),
    Recurring {
        anchor: SimpleDate,
        pattern: RangeDate,
        duration: Duration,
        count: Option<usize>,
    },
}

/// Encode a simple date into a sortable string
fn encode_simple(s: &SimpleDate) -> String {
    let approx = if s.approximate { "A" } else { "E" };
    let mut buf = String::new();

    let d = &s.date;

    if let Some(y) = d.year { buf.push_str(&format!("{:04}", y)); }
    if let Some(m) = d.month { buf.push_str(&format!("-{:02}", m.number_from_month())); }
    if let Some(day) = d.day { buf.push_str(&format!("-{:02}", day)); }
    if let Some(h) = d.hour { buf.push_str(&format!("T{:02}", h)); }
    if let Some(min) = d.minute { buf.push_str(&format!(":{:02}", min)); }
    if let Some(sec) = d.second { buf.push_str(&format!(":{:02}", sec)); }

    let tz_str = d.timezone.name();

    format!("S|{}|{}|TZ={}", approx, buf, tz_str)
}

/// Encode a duration in ISO 8601-style
fn encode_duration(d: &Duration) -> String {
    format!(
        "P{}Y{}M{}DT{}H{}M{}S",
        d.years, d.months, d.days,
        d.hours, d.minutes, d.seconds
    )
}

/// Parse a duration from ISO 8601 string
fn parse_duration<E: de::Error>(s: &str) -> Result<Duration, E> {
    if !s.starts_with('P') { return Err(E::custom("Duration must start with P")); }

    let mut years = 0; let mut months = 0; let mut days = 0;
    let mut hours = 0; let mut minutes = 0; let mut seconds = 0;

    let (date_part, time_part) = match s.split_once('T') {
        Some((d, t)) => (d, t),
        None => (s, ""),
    };

    let mut rest = &date_part[1..]; // skip P
    if let Some((v, r)) = rest.split_once('Y') { years = v.parse().map_err(E::custom)?; rest = r; }
    if let Some((v, r)) = rest.split_once('M') { months = v.parse().map_err(E::custom)?; rest = r; }
    if let Some((v, r)) = rest.split_once('D') { days = v.parse().map_err(E::custom)?; rest = r; }

    let mut trest = time_part;
    if let Some((v, r)) = trest.split_once('H') { hours = v.parse().map_err(E::custom)?; trest = r; }
    if let Some((v, r)) = trest.split_once('M') { minutes = v.parse().map_err(E::custom)?; trest = r; }
    if let Some((v, r)) = trest.split_once('S') { seconds = v.parse().map_err(E::custom)?; }

    Ok(Duration { years, months, days, hours, minutes, seconds })
}

/// Parse a simple date from the string including its TZ
fn parse_simple<E>(approx_flag: &str, body_with_tz: &str) -> Result<SimpleDate, E>
where E: de::Error
{
    let (body, tz_str) = if let Some((b, tz)) = body_with_tz.split_once("|TZ=") { (b, tz) } else { (body_with_tz, "UTC") };

    let approximate = match approx_flag {
        "A" => true,
        "E" => false,
        _ => return Err(E::custom("Invalid approximate flag")),
    };

    let mut year = None; let mut month = None; let mut day = None;
    let mut hour = None; let mut minute = None; let mut second = None;

    let (date_part, time_part) = match body.split_once('T') { Some((d, t)) => (d, Some(t)), None => (body, None) };
    let mut dparts = date_part.split('-');
    if let Some(y) = dparts.next() { year = Some(y.parse().map_err(E::custom)?); }
    if let Some(m) = dparts.next() { month = Some(Month::try_from(m.parse::<u8>().map_err(E::custom)?).map_err(E::custom)?); }
    if let Some(d) = dparts.next() { day = Some(d.parse().map_err(E::custom)?); }

    if let Some(tp) = time_part {
        let mut tparts = tp.split(':');
        if let Some(h) = tparts.next() { hour = Some(h.parse().map_err(E::custom)?); }
        if let Some(m) = tparts.next() { minute = Some(m.parse().map_err(E::custom)?); }
        if let Some(s) = tparts.next() { second = Some(s.parse().map_err(E::custom)?); }
    }

    let timezone = Tz::from_str(tz_str).map_err(E::custom)?;

    Ok(SimpleDate {
        date: DateRepr { timezone, year, month, day, hour, minute, second },
        approximate,
    })
}

impl Serialize for Date {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where S: Serializer
    {
        let s = match self {
            Date::Simple(simple) => encode_simple(simple),
            Date::Range(range) => {
                let start = range.start.as_ref().map(encode_simple).unwrap_or_default();
                let end = range.end.as_ref().map(encode_simple).unwrap_or_default();
                format!("R|{}|{}", start, end)
            },
            Date::Recurring { anchor, pattern, duration, count } => {
                let anchor_s = encode_simple(anchor);
                let ps = pattern.start.as_ref().map(encode_simple).unwrap_or_default();
                let pe = pattern.end.as_ref().map(encode_simple).unwrap_or_default();
                let dur = encode_duration(duration);
                let cnt = count.map(|c| c.to_string()).unwrap_or_default();
                format!("C|{}|{}|{}|{}|{}", anchor_s, ps, pe, dur, cnt)
            }
        };
        serializer.serialize_str(&s)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where D: Deserializer<'de>
    {
        struct DateVisitor;
        impl<'de> Visitor<'de> for DateVisitor {
            type Value = Date;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "a sortable date string with timezone")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where E: de::Error
            {
                let parts: Vec<&str> = v.split('|').collect();
                match parts.get(0) {
                    Some(&"S") => {
                        if parts.len() != 4 { return Err(E::custom("Invalid simple date")); }
                        Ok(Date::Simple(parse_simple(parts[1], &format!("{}|TZ={}", parts[2], parts[3]))?))
                    },
                    Some(&"R") => {
                        if parts.len() != 3 { return Err(E::custom("Invalid range")); }
                        let start = if parts[1].is_empty() { None } else { Some(parse_simple("E", parts[1])?) };
                        let end = if parts[2].is_empty() { None } else { Some(parse_simple("E", parts[2])?) };
                        Ok(Date::Range(RangeDate { start, end }))
                    },
                    Some(&"C") => {
                        if parts.len() != 6 { return Err(E::custom("Invalid recurrence")); }
                        let anchor = parse_simple("E", parts[1])?;
                        let ps = if parts[2].is_empty() { None } else { Some(parse_simple("E", parts[2])?) };
                        let pe = if parts[3].is_empty() { None } else { Some(parse_simple("E", parts[3])?) };
                        let duration = parse_duration::<E>(parts[4])?;
                        let count = if parts[5].is_empty() { None } else { Some(parts[5].parse().map_err(E::custom)?) };
                        Ok(Date::Recurring { anchor, pattern: RangeDate { start: ps, end: pe }, duration, count })
                    },
                    _ => Err(E::custom("Unknown date type")),
                }
            }
        }
        deserializer.deserialize_str(DateVisitor)
    }
}
