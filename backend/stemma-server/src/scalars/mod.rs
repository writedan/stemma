/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The scalars the host itself provides (D18).
//!
//! Plugins used to declare their own `String`, `Uri`, date and number
//! scalars, which meant every plugin reinvented them and none could agree.
//! The host now ships one of each, written in Rust rather than WASM, and
//! schemas name them as `host::string`, `host::date` and so on. A plugin may
//! still declare scalars of its own (phase 4).
//!
//! Every host scalar can:
//!
//! * `validate` a JSON value from a client and return its stored form;
//! * `parse` what a person typed (English only for now; `locale` is
//!   reserved for other languages);
//! * `format` a stored value for a person to read;
//! * give an `input_hint` explaining, in plain words, what to type;
//! * produce `index_key`s for searching (D20, D37). Text gets a neutral key
//!   and, when the record says which language it is in, a language key.
//!   Every other key sorts as a string the way its value sorts, so the
//!   database can compare keys directly. A date gives two keys, the start
//!   and end of the time it covers.
//!
//! Messages are written for the people using Stemma, who are mostly not
//! technical: they say what is wrong and what to type instead.

pub mod date;
pub mod text;

use query_builder::values::PropertyValue;
use serde::Serialize;
use serde_json::{json, Value as Json};
use stemma_date::{DateRepr, Encodable};

/// The plugin ID under which host scalars live in the schema graph.
pub const HOST_PLUGIN: &str = "host";

/// The local scheme number of the host's scalars.
pub const HOST_SCHEME: i64 = 0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScalarError {
    pub message: String,
}

impl ScalarError {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl std::fmt::Display for ScalarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ScalarError {}

/// A problem with typed input, with the byte range it concerns when that is
/// narrower than the whole input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParseError {
    pub message: String,
    pub span: Option<(usize, usize)>,
}

impl ParseError {
    pub fn new(message: impl Into<String>, span: Option<(usize, usize)>) -> Self {
        Self { message: message.into(), span }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InputHint {
    pub text: String,
    pub examples: Vec<String>,
}

/// Settings that change search keys. Changing any of them means every key
/// must be rebuilt (phase 2's reindex).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyConfig {
    /// How far an approximate date reaches either side, in years.
    pub approx_years: u32,
}

impl Default for KeyConfig {
    fn default() -> Self {
        Self { approx_years: 10 }
    }
}

impl KeyConfig {
    /// Reads `STEMMA_APPROX_YEARS`, defaulting to 10.
    pub fn from_env() -> Self {
        let approx_years = std::env::var("STEMMA_APPROX_YEARS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(10);
        Self { approx_years }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostScalar {
    String,
    Uri,
    Language,
    Date,
    Timestamp,
    Int,
    Float,
    Point,
    Bool,
    Blob,
}

impl HostScalar {
    pub const ALL: [HostScalar; 10] = [
        HostScalar::String,
        HostScalar::Uri,
        HostScalar::Language,
        HostScalar::Date,
        HostScalar::Timestamp,
        HostScalar::Int,
        HostScalar::Float,
        HostScalar::Point,
        HostScalar::Bool,
        HostScalar::Blob,
    ];

    /// The bare name, as stored on the `:SchemeScalar` node.
    pub fn name(self) -> &'static str {
        match self {
            HostScalar::String => "string",
            HostScalar::Uri => "uri",
            HostScalar::Language => "language",
            HostScalar::Date => "date",
            HostScalar::Timestamp => "timestamp",
            HostScalar::Int => "int",
            HostScalar::Float => "float",
            HostScalar::Point => "point",
            HostScalar::Bool => "bool",
            HostScalar::Blob => "blob",
        }
    }

    /// Accepts `string`, `host:string` or `host::string`.
    pub fn from_name(name: &str) -> Option<HostScalar> {
        let bare = name
            .strip_prefix("host::")
            .or_else(|| name.strip_prefix("host:"))
            .unwrap_or(name);
        HostScalar::ALL.into_iter().find(|s| s.name() == bare)
    }

    /// What to call this kind of value when talking to a person.
    pub fn display(self) -> &'static str {
        match self {
            HostScalar::String => "text",
            HostScalar::Uri => "web address",
            HostScalar::Language => "language",
            HostScalar::Date => "date",
            HostScalar::Timestamp => "date and time",
            HostScalar::Int => "whole number",
            HostScalar::Float => "number",
            HostScalar::Point => "map position",
            HostScalar::Bool => "yes or no",
            HostScalar::Blob => "file",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            HostScalar::String => "Any text.",
            HostScalar::Uri => "A web address or other URI, including its scheme (such as https:).",
            HostScalar::Language => "A language, written as a BCP 47 language tag such as en or de-AT.",
            HostScalar::Date => "A date, a range of dates, or a repeating date, possibly approximate.",
            HostScalar::Timestamp => "An exact moment, stored as milliseconds since 1 January 1970 (UTC).",
            HostScalar::Int => "A whole number.",
            HostScalar::Float => "A number that may have a decimal part.",
            HostScalar::Point => "A latitude and longitude.",
            HostScalar::Bool => "Yes or no.",
            HostScalar::Blob => "A file kept by the server, identified by its SHA-256 hash.",
        }
    }

    /// Checks a value sent by a client and returns the form it is stored
    /// in (as JSON).
    pub fn validate(self, v: &Json) -> Result<Json, ScalarError> {
        let want = |what: &str| ScalarError::new(format!("This should be {what}."));
        match self {
            HostScalar::String => v.as_str().map(|s| json!(s)).ok_or_else(|| want("text")),
            HostScalar::Uri => {
                let s = v.as_str().ok_or_else(|| want("a web address written as text"))?;
                normalize_uri(s).map(Json::String)
            }
            HostScalar::Language => {
                let s = v.as_str().ok_or_else(|| want("a language tag written as text"))?;
                normalize_language(s).map(Json::String)
            }
            HostScalar::Date => {
                let s = v.as_str().ok_or_else(|| want("a date written as text"))?;
                let d = DateRepr::decode_verified(s).map_err(|_| {
                    ScalarError::new(format!("\"{s}\" isn't a date Stemma can store. Try typing it as words, like 21 March 1900."))
                })?;
                Ok(json!(d.encode().map_err(|e| ScalarError::new(e.to_string()))?))
            }
            HostScalar::Timestamp | HostScalar::Int => {
                v.as_i64().map(|i| json!(i)).ok_or_else(|| want("a whole number"))
            }
            HostScalar::Float => match v.as_f64() {
                Some(f) if f.is_finite() => Ok(json!(f)),
                _ => Err(want("a number")),
            },
            HostScalar::Point => {
                let s = v.as_str().ok_or_else(|| want("a position written as \"latitude,longitude\""))?;
                parse_point(s).map(Json::String).map_err(|e| ScalarError::new(e.message))
            }
            HostScalar::Bool => v.as_bool().map(Json::Bool).ok_or_else(|| want("yes or no")),
            HostScalar::Blob => {
                let s = v.as_str().ok_or_else(|| want("a file hash"))?;
                if s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()) {
                    Ok(json!(s.to_ascii_lowercase()))
                } else {
                    Err(ScalarError::new("This isn't a valid file reference."))
                }
            }
        }
    }

    /// Validates `v` and converts it to the property value stored on a node.
    pub fn to_property(self, v: &Json) -> Result<PropertyValue, ScalarError> {
        Ok(match self.validate(v)? {
            Json::String(s) => PropertyValue::String(s),
            Json::Bool(b) => PropertyValue::Boolean(b),
            Json::Number(n) if self == HostScalar::Float => PropertyValue::Float(n.as_f64().unwrap_or_default()),
            Json::Number(n) => PropertyValue::Integer(n.as_i64().unwrap_or_default()),
            other => return Err(ScalarError::new(format!("unexpected stored form {other}"))),
        })
    }

    /// Turns typed input into a stored value.
    pub fn parse(self, input: &str, _locale: &str) -> Result<Json, ParseError> {
        let whole = Some((0, input.len()));
        let t = input.trim();
        match self {
            HostScalar::String => Ok(json!(input)),
            HostScalar::Uri => normalize_uri(t).map(Json::String).map_err(|e| ParseError::new(e.message, whole)),
            HostScalar::Language => normalize_language(t)
                .map(Json::String)
                .map_err(|e| ParseError::new(e.message, whole)),
            HostScalar::Date => {
                let d = date::parse(input)?;
                Ok(json!(d.encode().map_err(|e| ParseError::new(e.to_string(), whole))?))
            }
            HostScalar::Timestamp => parse_timestamp(t).map(|ms| json!(ms)).ok_or_else(|| {
                ParseError::new(
                    "Please type a date and time like 2026-12-11 20:57, or 2026-12-11T20:57:00Z.",
                    whole,
                )
            }),
            HostScalar::Int => t
                .replace([',', '_', ' '], "")
                .parse::<i64>()
                .map(|i| json!(i))
                .map_err(|_| ParseError::new("Please type a whole number, like 3 or 1850.", whole)),
            HostScalar::Float => match t.replace([',', '_', ' '], "").parse::<f64>() {
                Ok(f) if f.is_finite() => Ok(json!(f)),
                _ => Err(ParseError::new("Please type a number, like 3 or 51.5.", whole)),
            },
            HostScalar::Point => parse_point(t).map(Json::String),
            HostScalar::Bool => match t.to_lowercase().as_str() {
                "yes" | "y" | "true" => Ok(json!(true)),
                "no" | "n" | "false" => Ok(json!(false)),
                _ => Err(ParseError::new("Please type yes or no.", whole)),
            },
            HostScalar::Blob => self
                .validate(&json!(t))
                .map_err(|e| ParseError::new(e.message, whole)),
        }
    }

    /// Writes a stored value for a person to read. A blob may be given as
    /// `{ "hash", "size" }` to include its size.
    pub fn format(self, v: &Json, _locale: &str) -> Result<String, ScalarError> {
        match self {
            HostScalar::Date => {
                let s = self.validate(v)?;
                let d = DateRepr::decode_verified(s.as_str().unwrap_or_default()).map_err(|e| ScalarError::new(e.to_string()))?;
                Ok(date::format(&d))
            }
            HostScalar::Timestamp => {
                let ms = self.validate(v)?.as_i64().unwrap_or_default();
                let t = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
                    .ok_or_else(|| ScalarError::new("This moment is too far from today to show."))?;
                Ok(t.format("%-d %B %Y, %H:%M UTC").to_string())
            }
            HostScalar::Int => Ok(self.validate(v)?.to_string()),
            HostScalar::Float => Ok(format_float(self.validate(v)?.as_f64().unwrap_or_default())),
            HostScalar::Point => {
                let s = self.validate(v)?;
                Ok(s.as_str().unwrap_or_default().replace(',', ", "))
            }
            HostScalar::Bool => Ok(if self.validate(v)?.as_bool().unwrap_or_default() { "Yes" } else { "No" }.to_string()),
            HostScalar::Blob => {
                let (hash, size) = match v {
                    Json::Object(o) => (o.get("hash").cloned().unwrap_or(Json::Null), o.get("size").and_then(Json::as_u64)),
                    other => (other.clone(), None),
                };
                let hash = self.validate(&hash)?;
                let short = &hash.as_str().unwrap_or_default()[..8];
                Ok(match size {
                    Some(n) => format!("{} {short}", format_size(n)),
                    None => format!("file {short}"),
                })
            }
            HostScalar::String | HostScalar::Uri | HostScalar::Language => {
                Ok(self.validate(v)?.as_str().unwrap_or_default().to_string())
            }
        }
    }

    pub fn input_hint(self, _locale: &str) -> InputHint {
        let (text, examples): (&str, &[&str]) = match self {
            HostScalar::String => ("Type the text exactly as you want it kept.", &["John Smith"]),
            HostScalar::Uri => (
                "Type the full web address, starting with https:// (or another scheme such as mailto:).",
                &["https://www.familysearch.org", "mailto:jane@example.com"],
            ),
            HostScalar::Language => (
                "Type the short code for the language, such as en for English, de for German or fr for French.",
                &["en", "de", "fr-CA"],
            ),
            HostScalar::Date => (
                "Type a date the way you would write it. If you're not sure, start with \"about\". You can also \
                 write \"before 1900\", \"after 1900\", or \"1900 to 1910\". Use ? for an end you don't know.",
                &["21 March 1900", "March 1900", "1900", "about 1900", "before 1900", "between 1900 and 1910", "1900 to ?"],
            ),
            HostScalar::Timestamp => (
                "Type the date, then the time on a 24-hour clock, in UTC.",
                &["2026-12-11 20:57"],
            ),
            HostScalar::Int => ("Type a whole number, with no decimal point.", &["3", "1850"]),
            HostScalar::Float => ("Type a number. You can use a decimal point.", &["3", "51.5"]),
            HostScalar::Point => (
                "Type the latitude, a comma, then the longitude. South and west are negative.",
                &["51.5007, -0.1246"],
            ),
            HostScalar::Bool => ("Type yes or no.", &["yes", "no"]),
            HostScalar::Blob => ("Files are added by uploading them, not by typing.", &[]),
        };
        InputHint {
            text: text.to_string(),
            examples: examples.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Search keys for `v`. Text gives the neutral key first, then a
    /// language key when `lang` is given. A date gives its start and end
    /// (or nothing when unknown). Every other scalar gives one key that
    /// sorts like the value.
    pub fn index_key(self, v: &Json, lang: Option<&str>, config: &KeyConfig) -> Result<Vec<String>, ScalarError> {
        let v = self.validate(v)?;
        Ok(match self {
            HostScalar::String => {
                let s = v.as_str().unwrap_or_default();
                let mut keys = vec![text::neutral_key(s)];
                if let Some(lang) = lang {
                    keys.push(text::language_key(s, lang));
                }
                keys
            }
            HostScalar::Uri | HostScalar::Point | HostScalar::Blob => vec![v.as_str().unwrap_or_default().to_string()],
            HostScalar::Language => vec![v.as_str().unwrap_or_default().to_ascii_lowercase()],
            HostScalar::Date => {
                let d = DateRepr::decode_verified(v.as_str().unwrap_or_default()).map_err(|e| ScalarError::new(e.to_string()))?;
                match stemma_date::span(&d, config.approx_years) {
                    Some((start, end)) => vec![start.sort_key(), end.sort_key()],
                    None => Vec::new(),
                }
            }
            HostScalar::Timestamp | HostScalar::Int => vec![int_key(v.as_i64().unwrap_or_default())],
            HostScalar::Float => vec![float_key(v.as_f64().unwrap_or_default())],
            HostScalar::Bool => vec![v.as_bool().unwrap_or_default().to_string()],
        })
    }
}

fn normalize_uri(s: &str) -> Result<String, ScalarError> {
    let uri = fluent_uri::Uri::parse(s).map_err(|_| {
        ScalarError::new(format!(
            "\"{s}\" isn't a complete web address. It should start with something like https://"
        ))
    })?;
    Ok(uri.normalize().as_str().to_string())
}

fn normalize_language(s: &str) -> Result<String, ScalarError> {
    let tag = language_tags::LanguageTag::parse(s)
        .map_err(|_| ScalarError::new(format!("\"{s}\" isn't a language code. Try en for English or de for German.")))?;
    let tag = tag.canonicalize().unwrap_or(tag);
    Ok(tag.as_str().to_string())
}

fn parse_point(s: &str) -> Result<String, ParseError> {
    let bad = || ParseError::new("Please type a position as latitude, longitude, like 51.5007, -0.1246.", Some((0, s.len())));
    let parts: Vec<&str> = s.split([',', ' ']).filter(|p| !p.is_empty()).collect();
    let [lat, lon] = parts.as_slice() else { return Err(bad()) };
    let lat: f64 = lat.parse().map_err(|_| bad())?;
    let lon: f64 = lon.parse().map_err(|_| bad())?;
    if !(-90.0..=90.0).contains(&lat) {
        return Err(ParseError::new("The latitude must be between -90 and 90.", Some((0, s.len()))));
    }
    if !(-180.0..=180.0).contains(&lon) {
        return Err(ParseError::new("The longitude must be between -180 and 180.", Some((0, s.len()))));
    }
    Ok(format!("{lat},{lon}"))
}

fn parse_timestamp(s: &str) -> Option<i64> {
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp_millis());
    }
    for f in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"] {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, f) {
            return Some(t.and_utc().timestamp_millis());
        }
    }
    None
}

fn format_float(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

pub fn format_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut size = n as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit + 1 < UNITS.len() {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} bytes")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

/// `I` then the value shifted to be non-negative, as 20 digits.
fn int_key(i: i64) -> String {
    format!("I{:020}", i as i128 - i64::MIN as i128)
}

/// `F` then the float's bits, flipped so that the hex sorts like the
/// number.
fn float_key(f: f64) -> String {
    let bits = f.to_bits();
    let ordered = if bits >> 63 == 1 { !bits } else { bits | (1 << 63) };
    format!("F{ordered:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(s: HostScalar, v: Json) -> Vec<String> {
        s.index_key(&v, None, &KeyConfig::default()).unwrap()
    }

    #[test]
    fn names_resolve_in_every_spelling() {
        for s in HostScalar::ALL {
            assert_eq!(HostScalar::from_name(s.name()), Some(s));
            assert_eq!(HostScalar::from_name(&format!("host:{}", s.name())), Some(s));
            assert_eq!(HostScalar::from_name(&format!("host::{}", s.name())), Some(s));
        }
        assert_eq!(HostScalar::from_name("host::nope"), None);
    }

    #[test]
    fn typed_input_round_trips_through_format() {
        let cases: &[(HostScalar, &str)] = &[
            (HostScalar::String, "Alice Smith"),
            (HostScalar::Uri, "https://example.com/a"),
            (HostScalar::Language, "de-AT"),
            (HostScalar::Date, "21 March 1900"),
            (HostScalar::Date, "about 1855"),
            (HostScalar::Date, "1900 to ?"),
            (HostScalar::Int, "1850"),
            (HostScalar::Float, "51.5"),
            (HostScalar::Point, "51.5007, -0.1246"),
            (HostScalar::Bool, "Yes"),
        ];
        for (s, input) in cases {
            let stored = s.parse(input, "en").unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(s.validate(&stored).unwrap(), stored, "{input} validates as stored");
            let shown = s.format(&stored, "en").unwrap();
            assert_eq!(shown, *input, "{s:?}");
            assert_eq!(s.parse(&shown, "en").unwrap(), stored, "{input} reads back");
        }
    }

    #[test]
    fn stored_values_map_to_properties() {
        assert_eq!(HostScalar::Int.to_property(&json!(3)).unwrap(), PropertyValue::Integer(3));
        assert_eq!(HostScalar::Float.to_property(&json!(3)).unwrap(), PropertyValue::Float(3.0));
        assert_eq!(HostScalar::Bool.to_property(&json!(true)).unwrap(), PropertyValue::Boolean(true));
        assert_eq!(
            HostScalar::Date.to_property(&json!("A+1855")).unwrap(),
            PropertyValue::String("A+1855".into())
        );
        assert!(HostScalar::Int.to_property(&json!("3")).is_err());
        assert!(HostScalar::Float.validate(&json!(f64::NAN)).is_err());
        assert!(HostScalar::Date.validate(&json!("1900")).is_err());
    }

    #[test]
    fn uris_need_a_scheme_and_languages_are_canonical() {
        assert!(HostScalar::Uri.validate(&json!("example.com")).is_err());
        assert_eq!(
            HostScalar::Uri.validate(&json!("HTTPS://Example.COM/a")).unwrap(),
            json!("https://example.com/a")
        );
        assert!(HostScalar::Language.validate(&json!("not a tag")).is_err());
        assert_eq!(HostScalar::Language.validate(&json!("iw")).unwrap(), json!("he"));
    }

    #[test]
    fn text_keys_follow_d37() {
        let k = |s: &str, lang: Option<&str>| HostScalar::String.index_key(&json!(s), lang, &KeyConfig::default()).unwrap();
        assert_eq!(k("İstanbul", None), k("Istanbul", None));
        assert_eq!(k("İstanbul", None), k("istanbul", None));
        assert_eq!(k("Müller", None), k("Muller", None));
        assert_eq!(k("İstanbul", Some("tr")), vec!["istanbul".to_string(), "istanbul".to_string()]);
        assert_eq!(k("Müller", Some("de")).len(), 2);
    }

    #[test]
    fn number_and_time_keys_sort_like_their_values() {
        let ints = [i64::MIN, -1000, -1, 0, 1, 7, 1000, i64::MAX];
        for w in ints.windows(2) {
            assert!(keys(HostScalar::Int, json!(w[0]))[0] < keys(HostScalar::Int, json!(w[1]))[0]);
            assert!(keys(HostScalar::Timestamp, json!(w[0]))[0] < keys(HostScalar::Timestamp, json!(w[1]))[0]);
        }
        let floats = [f64::MIN, -1e10, -1.5, -0.0001, 0.0, 0.0001, 1.5, 1e10, f64::MAX];
        for w in floats.windows(2) {
            assert!(
                keys(HostScalar::Float, json!(w[0]))[0] < keys(HostScalar::Float, json!(w[1]))[0],
                "{} < {}",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn date_keys_are_the_span_and_sort_bce_first() {
        assert_eq!(keys(HostScalar::Date, json!("+1900")), vec!["D1001900-01-01", "D1001900-12-31"]);
        assert_eq!(keys(HostScalar::Date, json!("?")), Vec::<String>::new());
        assert_eq!(keys(HostScalar::Date, json!("+1900/?"))[1], "D9999999-99-99");
        let bce = keys(HostScalar::Date, json!("-0100"));
        let ce = keys(HostScalar::Date, json!("+0001"));
        assert!(bce[0] < ce[0]);
        let approx = HostScalar::Date
            .index_key(&json!("A+1855"), None, &KeyConfig { approx_years: 5 })
            .unwrap();
        assert_eq!(approx, vec!["D1001850-01-01", "D1001860-12-31"]);
    }

    #[test]
    fn blobs_format_with_their_size() {
        let hash = "ab".repeat(32);
        assert_eq!(HostScalar::Blob.format(&json!(hash), "en").unwrap(), "file abababab");
        assert_eq!(
            HostScalar::Blob.format(&json!({"hash": hash, "size": 1_572_864}), "en").unwrap(),
            "1.5 MB abababab"
        );
        assert!(HostScalar::Blob.validate(&json!("abc")).is_err());
    }

    #[test]
    fn hints_are_plain() {
        let h = HostScalar::Date.input_hint("en");
        assert!(h.examples.contains(&"about 1900".to_string()));
        for s in HostScalar::ALL {
            assert!(!s.input_hint("en").text.is_empty());
        }
    }
}